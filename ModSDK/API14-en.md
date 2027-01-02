# API 14 development guide

Original Chinese document: [API14.md](API14.md)

This version retains `sh_mod_bind_v1` and the call frame layout. DLLs using the new entry points should specify `"min_api": 14` in the manifest's `native`. You can use the [Rust API](sh_mod_api/src/lib.rs) or the [C header file](include/sh_mod.h) directly without linking IronVoxel. These entry points do not depend on ACE.

## Fixed simulation steps

Declare `{"id":"my_mod:step","target":"fixed_step","method":"step"}` in the binding table. In single-player, on the host, or on the dedicated server, it is called once at the end of each simulation step. It is not called while paused. `tick` is the world step count, and `input` is the duration of this step in seconds. This is a global event; `owner` and `actor` are 0. To query by player ownership, use that town's operations or Hearthling events.

Only advance timers for moving objects, and pathfind again when a path becomes invalid or the target changes. Subscribe to `day_start` and `day_phase` for day changes and day/night phases respectively, and use `citizen_promoted` for completed job changes.

## Terrain and path queries

Call using `send(op, a, b, n)`. Coordinates are decimal integer tiles `x,y,z`, with Y pointing up. A standing tile is the space where the feet are. Out-of-bounds or unexplored input coordinates and invalid parameters return `INVALID`.

| op | a | b | n | Return value |
| --- | --- | --- | --- | --- |
| `CELL_INFO` | Coordinates | `surface_y` | 0 | Surface height |
| `CELL_INFO` | Coordinates | `walk` or `ride` | 0 | Whether a walking or mounted unit can stand there; 1 means yes |
| `CELL_INFO` | Coordinates | `clear` | Positive integer height | 1 if there is no obstruction within the specified height upward from this tile |
| `CELL_INFO` | Coordinates | `farm`, `stockpile`, or `building` | 0 | Field, stockpile, or building ID; 0 for empty ground |
| `ROUTE_FIND` | Start | One or more targets, separated by semicolons, up to 4096 bytes | 0 walking, 1 mounted | Number of tiles in the path, excluding the start. 0 if already arrived; -1 if no usable path was found |
| `ROUTE_POINT` | `x`, `y`, or `z` | Empty string | Zero-based index | Corresponding coordinate component |

The UI can use `CELL_INFO`. Pathfinding is limited to simulation callbacks, and results are retained only until the next pathfinding call or the end of the current callback. Walking uses Hearthling navigation. Mounted movement is in four directions, with a maximum height difference of two tiles per step. It requires solid support, three tiles of clearance, and headroom when stepping, and avoids ladders and scaffolding. Returns -1 if the path passes through unexplored tiles or exceeds the search budget. Queries do not move units or take over Hearthling tasks.

After selecting a Hearthling or a visible enemy, use `FIELD` to read `yaw_deg` to get the facing angle. Enemies also support `boss`, `moving`, and `scale_milli`. The first two return 0 or 1; the last is the model scale multiplied by 1000 and converted to an integer.

## Minimal Rust example

Use the same [build method as the gunner example](gunner/README-en.md#rebuilding), with `cdylib` and `sh_mod_api`. The following `src/lib.rs`, together with the binding table above, queries routes to two targets every 60 steps. Replace the example coordinates with explored standing tiles on the map.

```rust
use sh_mod_api::*;

//只在找到下一步时读取并记录坐标。
unsafe extern "C" fn step(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    if f.tick % 60 != 0 { return CONTINUE; }
    unsafe {
        let len = f.send(ROUTE_FIND, "12,9,15", "18,9,15;19,10,16", 1);
        if len > 0 {
            let [x, y, z] = ["x", "y", "z"].map(|axis| f.send(ROUTE_POINT, axis, "", 0));
            f.log(LOG_DEBUG, &format!("下一格 {x},{y},{z}"));
        }
    }
    CONTINUE
}

handlers! { "step" => step }
```

## Animation and rapid fire

In animation files, set `"sample_fps": 60` at the same level as `frames`. The default is 30 frames per second, and the sampling rate must be a finite positive number. Animation durations and the firing frames of ranged weapons are converted using the same sampling rate.

For main-hand weapons with `entity_data["sh_core:ranged_attack"]`, set `"volley": 3` in `entity_data["stonehearth:combat:weapon_data"]`. Each `active_frames` firing frame creates three independent projectiles at once, each calculating its hit and damage separately. The default is 1, and integers from 1 to 32 are allowed. To fire at different times, set separate firing frames.

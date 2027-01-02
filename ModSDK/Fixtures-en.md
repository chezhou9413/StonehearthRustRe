# Fixture Placement Conditions and Appearance States

Original Chinese document: [Fixtures.md](Fixtures.md)

Specify `"fixture_defs": "file(data/fixtures.json)"` at the top level of the mod manifest. Placement conditions can be declared by pure data packages; switching states uses `native.min_api = 2`. Replace `item` below with registered furniture that can be installed; resource paths are resolved from the folder containing this definition file.

```json
[
  {
    "item": "canals:pump",
    "requires": [
      { "type": "support", "offset": [1,-1,0] },
      { "type": "water", "offset": [0,-1,-1], "minimum": 8 },
      { "type": "air", "offset": [0,2,1] }
    ],
    "states": [
      { "name": "running", "model": "file(pump_on.qb)", "effect": "file(spray.json)" },
      { "name": "stalled", "model": "file(pump_stopped.qb)" }
    ]
  }
]
```

## Placement and construction

Specify `"build_on_site": true` in a placeable item's `components.stonehearth:entity_forms` to choose a location from the placement menu when no finished item is available, and have workers build it on site. Construction requires no materials, and canceling an unfinished template does not produce an item. Existing finished items in inventory can still be moved.

The same item can only be registered once. You can write only `requires` or only `states`. All extra conditions must be met at the same time, and the furniture's original footprint and support checks must also pass. `offset` is relative to the furniture's anchor point and rotates in 90-degree steps; each axis allows -16 to 16, and each cell may have only one condition.

| Condition | Meaning |
| --- | --- |
| `support` | Existing solid terrain, permanent buildings, or structures that will be built in the same blueprint. The fixture waits for the corresponding structure to be built; scaffolding and temporary ladders don't provide permanent support |
| `water` | Checks the actual water amount in the specified cell. `minimum` is from 1 to 16, where 16 is a full cell. Cells that are planned to be dug out or filled don't meet the requirement |
| `air` | The specified cell should be air, with no built obstacles or structures that will be built. The actual situation is rechecked during construction |

Extra conditions apply in the placement preview, on submit, when moving, in support checks for whole blueprints, and during installation steps. After installation, the surroundings are no longer checked continuously. To switch devices on and off dynamically, combine this with the [water API](Water-en.md).

## Calls

| Call | a | b | n | Result |
| --- | --- | --- | --- | --- |
| `FIXTURE_CAN_PLACE` | Anchor point text, e.g. `20,8,40` | Item short key or URI | Facing angle 0, 90, 180, 270 | 1 can place, 0 position doesn't fit. Only checks position; doesn't reserve inventory or stations; usable from UI |
| `FIXTURE_STATE` | State name for this item; empty string restores the original look | Empty | ID of the installed furniture | 1 accepted, 0 means the object, permission or state is invalid. Only the mod that declares that item's states may submit, and only in this town's simulation callbacks |

After selecting `furniture` or `station`, query the current state name with `read_string(":visual_state")`; the default state is empty. States are saved and synced together with the furniture. Only the client loads and draws QB models and effects; the server checks paths and the definition catalog. Replacement models use the original furniture's pivot and scale, temporarily overriding the original animation model; collision, pathfinding and production reservations stay unchanged. Effects reuse existing particle and light tracks, and the corresponding emitter is removed when leaving the state.

```rust
//在本包的模拟回调中切换到运转外观，actor 是已安装的家具编号。
let accepted = unsafe { call.send(FIXTURE_STATE, "running", "", call.actor.into()) };
```

## Segmented facilities and floating objects

Declare `extension` in an item row of `fixture_defs`, or use `floating_mm` to specify the decoration's height relative to the water surface, in thousandths of a tile. Extension length, retraction, and relocation are processed by the host; select the facility and operate it from its panel. Waterway `pipe` is still operated through pump connection commands.

| Field | Constraints and purpose |
| --- | --- |
| `kind` | `bridge` can be stood on; `ladder` can be climbed; `axle` connects its end to the power transmission network; `fixture` and `decoration` draw extendable segments; `pipe` uses waterways |
| `max_length` | Maximum number of segments that can be connected in each direction, 1 to 64 |
| `axes` | 1 to 6 entries; `direction` consists of unique local unit axis directions. Segment n occupies the inclusive range from `direction × n` plus `lo` to `hi`; the first segment starts outside the anchor point |
| `axes[].model` | Non-empty model list, using `命名空间/目录/模型.qb#矩阵名`. The root-level `random` determines whether models are randomly chosen per segment or cycled in order |
| `axes[].origin`, `offset`, `turn`, `scale` | First segment position and pivot offsets after rotation are in thousandths of a tile; rotation angles are integer multiples of 90 degrees; scale is in ten-thousandths of a tile |
| `opened`, `end` | Optional; replaces the root model or adds an end model when extended. A gearbox's end occupies one additional tile beyond the last segment |

The `refits` in the activity table can provide two commands for the same item on automatic doors. Use `door: true` to close a livestock gate and `door: false` to open it; jobs are restricted by each entry's `jobs` list. Once closed, pasture animals cannot pass through on their own.

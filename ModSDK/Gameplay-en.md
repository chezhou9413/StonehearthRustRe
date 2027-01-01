# Gameplay Queries, Work and Events

Original Chinese document: [Gameplay.md](Gameplay.md)

For DLL declarations, binding and calling conventions, see the [native entry point](README-en.md#native-entry-point). This page explains what data each kind of callback can read and what operations it can submit.

## Starting from the gunner

First generate the example following the [usage guide](gunner/README-en.md). The [manifest](gunner/manifest.json) specifies the DLL, combat skills, components and minimum API level. The [native definitions](gunner/data/native.json) bind the character window, player commands, hit events and damage patches to four functions in the [Rust source](gunner/src/lib.rs).

## Calling phases

| Callback | Available operations |
| --- | --- |
| `definition` | `subject` is the merged target JSON. `read_string(":aliases")` returns a sorted JSON array of aliases. Passing the full alias of another definition reads the merged result. `PATCH_DEF` only writes the current target, at most once per call |
| `ui` | `GET`, `QUERY`, selecting objects, fields, `CAN_WORK`, [interface controls](UI-en.md) and `UI_ACTION`. Reads the last synced data on the client |
| `action`, `work`, `timer`, `story` and world events | The host or dedicated server queries and submits gameplay commands. `owner` is the executing town |
| Numeric prefix/postfix | Only computes with the numbers and identifiers provided in `Call`; can't call world services |

`send(op, a, b, n)` takes two UTF-8 strings and one integer. Omitted text uses `""`, and omitted integers use 0. Invalid requests return `INVALID`. Numeric fields can legitimately be zero. When reading text, missing fields return an empty string. The C API uses the `SH_` constants of the same name in [sh_mod.h](include/sh_mod.h).

## Querying and selecting objects

Put the query name in `QUERY` of `a`. `api_level` returns the API level provided by the host, and `ticks_per_second` returns the number of steps per simulation second. `town_citizens`, `gold`, `tier` and `alert` belong to the executing town. Put the item short key or URI in `stock` of `b`; it returns the number of physical items in this town that can be picked up, excluding reserved goods. Put the recipe ID in `can_learn` of `b`; it returns whether this town can learn it. Use `stock` to check available materials.

`SELECT` selects by identifier, and `SELECT_NTH` selects by index starting from 0. Success returns 1; if not found, it returns 0 and clears the selection. A selection is only valid within this callback. Save hearthling IDs and stable identifiers, and avoid using catalog indexes as references across saves.

| `a` | `SELECT` and `b` of `n` | `SELECT_NTH` and `b` of `n` | Enumeration length |
| --- | --- | --- | --- |
| `citizen` | Empty, hearthling ID | Empty, index in this town | `QUERY town_citizens` |
| `hostile` | Empty, enemy ID | Empty, index of enemy visible to this town | `QUERY hostiles` |
| `skill` | Skill name, 0 | Empty, skill index | `QUERY skills` |
| `status` | Status name, 0 | Empty, status index | `QUERY statuses` |
| `building` | Empty, building ID | Empty, index in this town | `QUERY town_buildings` |
| `furniture` | Empty, furniture ID | Empty, index of installed furniture in this town | `QUERY furniture` |
| `object` | Empty, physical item ID | Empty, index of queryable physical items in this town | `QUERY objects`; see [entity components](Components-en.md) for the scope |
| `item` | Short key or URI, 0 | Empty, item index | `QUERY resources` |
| `crop` | Short key or URI, 0 | Empty, crop index | `QUERY crops` |
| `job` | Full job alias, 0 | Empty, job index | `QUERY jobs` |
| `recipe` | Recipe ID, job index | Full job alias, recipe index | After selecting a job, read `FIELD recipes`; only contains recipes unlocked in this town |
| `work` | Local work name in this package, 0 | Empty, global work index | `QUERY work_count` |
| `station` | Local work name in this package, station entity ID | Local work name in this package, station index | After selecting work, read `FIELD stations`; includes equivalent devices in this town that are occupied or temporarily unreachable |

Rust provides the helper methods `select_entity`, `select_citizen`, `select_def`, `select_nth` and `field`. The code below goes inside a host callback; `f` is a borrowed `&Call`.

```rust
unsafe {
    if f.select_citizen(f.actor) && f.field("can_level") == Some(1) {
        let name = f.read_string(":name").unwrap_or_default();
        let wood = f.send(QUERY, "stock", "wood", 0);
        f.send(UI_LABEL, "", &format!("{name} · 可用木材 {wood}"), 0);
    }
}
```

Use `send(FIELD, "字段名", "", 0)` to get an integer, and `read_string(":字段名")` to get text. Boolean values are 0 or 1. Character coordinates are rounded down, current experience drops decimals, and health and needs are rounded.

| Object | Integer fields | Text fields |
| --- | --- | --- |
| Hearthling | `id owner job level xp xp_next can_level highest_level mind body spirit diligence diligence_bonus hp max_hp energy sleepiness happiness incapacitated x y z work_remaining work_ticks work_station work_delivered work_required` | `name job status work work_phase` |
| Item | `index worth stock` | `name uri key icon` |
| Crop | `index min_level stages` | `name uri key icon description product` |
| Job | `index combat crafter max_level staff highest_level recipes orders` | `uri name icon` |
| Recipe | `job min_level worth inputs outputs input_amount output_amount work_ms` | `id job name description icon workshop category` |
| Work | `ticks min_level param stations units inputs outputs input_amount output_amount` | `id job name description station` |
| Station | `id owner x y z` | `uri name icon` |

- For a hearthling's `highest_level`, use `b` to specify the full job alias. `xp_next` is the full experience needed to level up from the current level. `:work` is the full ID of the current mod work, empty when idle.
- Recipe ingredients and products are numbered from 0. `input_amount` and `output_amount` use `n` to specify the index. `:ingredient/0` is the ingredient display name, `:input/0` is the specified item URI, `:material/0` is the material category, and `:output/0` is the product URI. Category ingredients may not have a fixed item URI.
- A work's `:station` is the required station URI. `stations` is the number of installed stations that can be listed; after selecting a station, read `FIELD id` to get the entity ID. `units` is the total number of ingredient pieces. `inputs` and `outputs` are the number of ingredient and product rows; read each row's URI with `:input/0`, `:output/0` and so on, and quantities with `input_amount` and `output_amount`, putting the row number in `n`.
- A hearthling's `work_station` is the ID of the station actually occupied, or 0 if there's no station. `work_delivered` and `work_required` are the number of pieces delivered and required. `:work_phase` may be, in order, `prepare`, `fetch`, `pickup`, `travel`, `deliver`, `work`, `settle`. Fetching and delivering can repeat over several trips. `work_remaining` only decreases during the actual operating phase.
- A work's `param` uses `n` to specify values 0 to 3 of `params`, truncated to integers when queried. Settlement callbacks can read the original floating-point numbers from `Call.params`.

After selecting a hearthling, `:mainhand` returns the name of the worn or job-issued main-hand weapon. `FIELD` queries `attack_power`, `attack_range` and `armor_pierce_pct` give the rounded attack, range and armor-piercing percentage respectively. `volley` is the number of projectiles a custom main-hand weapon fires per round.

## Cross-map squads

The API level 9 `action` callback can temporarily move Hearthlings from this town to a separate map. Each operation identifier hosts a separate squad for each town, and clients can only request actions through `UI_ACTION`. Use `FIELD can_leave` to check departure eligibility, and `FIELD defense` to query current defenses.

| Command | a | b | n |
| --- | --- | --- | --- |
| `MAP_DEPART` | JSON array of Hearthling IDs, for example `[6,9]` | Non-empty map state text | 0 |
| `MAP_RETURN` | JSON array of IDs and remaining health, for example `[[6,80],[9,13]]` | Empty | Job experience gained by each Hearthling |

On departure, the town must have made camp, the list must contain no duplicates, and some Hearthlings must remain behind. The host clears work, reservations, and carried goods; equipment stays with the original Hearthlings. The mod pays costs through the same callback's `TAKE`. Both commands are only applied when they return 1 and the callback succeeds. Each callback is limited to one transfer and cannot mix in deliveries, commission abandonment, or machine material retrieval.

If the entry point is `my_pack:visit`, map state is automatically saved in this package's `visit/{owner}`. Query it with `read_string` and update it in later operations with `PUT_TEXT`. State is synchronized with saves, snapshots, and incremental multiplayer updates. Do not write this key separately in departure and return callbacks. The server calculates results from persistent state; do not directly use health or loot passed in by the client.

The return list must contain exactly all of the original Hearthlings. Health must be a positive integer, capped at the actual maximum health. The host clears the map state after returning the Hearthlings. Squads must return to town before disabling the mod that provides the operation entry point.

## Background map simulation

Native mods that need to advance expedition maps periodically should declare `native.min_api = 10`. If this package already has a `my_pack:visit` operation entry point, bind the background callback as follows.

```json
{
  "id": "my_pack:progress",
  "target": "map_tick",
  "method": "progress",
  "subject": "my_pack:visit"
}
```

`subject` must point to the full `action` identifier in the same namespace. While the squad is away, the host or dedicated server calls the handler at a simulated frequency of about once per second per map. Time does not accumulate while paused or while the owning player is offline. Expedition squads continue to be simulated after returning to the town view.

`owner` is the player who owns the town, `actor` is the persistent ID of one Hearthling in the squad, `args[0]` is the number of members, and `input` is the combined simulated seconds for this call. Use `read_string` to read this package's `visit/{owner}`, update progress based on this elapsed time, and submit it through `PUT_TEXT`. Departure and return are still handled by `action`. Turn-based mods can omit this binding.

## Batch map layers

Extensions of `native.min_api = 11` can register `map_columns`; the optional `subject` restricts it to the full identifier of a biome. Only towns that enable the provider mount external terrain layers. The original map's harvesting, building, mining, and pathfinding areas remain unchanged.

```json
{ "id": "frontier:uplands", "target": "map_columns", "method": "uplands" }
```

`input` is the world seed. `args` passes, in order, the region origin X and Z, the water level, and the maximum allowed terrain height. Calling `map_columns()` or service number `SH_MAP_COLUMNS` yields 4096 `MapColumn` values. The index is local Z multiplied by 64, plus local X. Each column's `distance` is the horizontal distance in tiles to the town boundary, and `edge` is the ground height of the nearest edge. Skip columns whose distance is zero; for other columns, fill in `height`, `surface`, `soil`, `rock`, and `depth`. All three materials must be valid solid terrain IDs.

Callbacks run on background generation threads and during camera queries. They must be concurrency-safe, produce deterministic results, and return `CONTINUE`. Do not retain buffers across calls. Layers are only for viewing and walking and do not accept persistent edits. Do not reuse town command callbacks to modify simulation state.

Native packages can retain the logical file name `bin/example.dll` in the manifest. Windows, Linux, and macOS deploy files with the same name as `.dll`, `.so`, and `.dylib` respectively. On Linux and macOS, remove the `lib` prefix from the Cargo output name. Each platform requires a separate build, and players must still explicitly grant trust.

## Work and settlement

```json
{
  "id": "my_pack:saw",
  "target": "work",
  "method": "finished",
  "subject": "stonehearth:jobs:carpenter",
  "label": "练习锯切",
  "params": [65, 0, 0, 0],
  "work": {
    "station": "stonehearth:carpenter:workbench",
    "inputs": [{"item": "wood", "count": 3}],
    "outputs": [{"item": "stonehearth:furniture:simple_wooden_chair", "count": 1}],
    "ticks": 400, "min_level": 1, "animation": "saw"
  }
}
```

`ticks` must be a positive integer; `animation` can be `fiddle`, `work` or `saw`. If `subject` is omitted, all jobs can take part. The meaning of `params` is up to the author; the example uses the first entry as base experience. Only this package can start and cancel its own work.

### Stations, pathfinding and ingredients

1. `station` takes a placeable furniture URI. Automatic mode chooses a reachable free device by distance and entity ID, following the equivalent-workbench rules. When a station is specified, only that ID is tried. Normal orders and mod work share station occupancy. If `station` is omitted, the hearthling returns to the starting cell to deliver; if `inputs` is also not specified, work starts right on the spot.
2. `inputs` uses specific item URIs or short keys, and `count` is a positive integer. Multiple rows of the same item are merged. Starting work checks this town's inventory and paths, and reserves and picks up physical items trip by trip. Ingredients not yet reserved before departure can still be picked up by other hearthlings. Supplies come from the ground or containers; on arrival, the hearthling rechecks distance, ownership and remaining goods.
3. If the path is blocked while walking, planning is done again. Alerts, turning off this job, cancelling, the station disappearing or not being able to get materials interrupt the work, release reservations and return remaining items in hand and at the work point to the scene. Expired food follows the existing spoilage rules.
4. On normal completion, the work binding is called only once. After a successful commit, the host consumes the delivered items together, and handles `outputs` and products added by the callback. On failure, materials are returned. **Don't call `inputs` again on materials in `TAKE`.**
5. `outputs` declares fixed physical items. Extra drops can call `WORK_PRODUCT` in the work callback. Each row's quantity is 1 to 65535, going through the `craft_yield` calculation. Variable quality, crafter signatures and shelf life share the rules of workshop crafting; finished items are placed near the work point and trigger `craft_completed`. Job experience is given by the mod calling `AWARD_XP` as needed.

Turret loading uses `work.load_gizmo` to specify the finished product, and must provide an empty base `station` and physical `inputs`. This kind of work matches the base's original item exactly, and switches the placed entity directly when finished. See [empty bases and loading](Combat-en.md#empty-bases-and-loading).

Work can declare automatic assignment conditions in `work.auto`. `START_WORK` is a direct command; it still checks the hearthling, job, station and materials, but isn't limited by automatic scheduling's time windows, priorities and stock targets. The hearthling field `work_automatic` indicates whether the current work was started by automatic assignment.

`WORK_STATUS` helps windows explain why work can't start. Return values are `WORK_READY`, `WORK_UNAVAILABLE`, `WORK_ROLE`, `WORK_NO_STATION`, `WORK_BUSY`, `WORK_BLOCKED`, `WORK_MISSING_INPUT` and `WORK_MISSING_FUEL`, meaning, in order, can start, hearthling unavailable, job or level doesn't match, no matching device, station busy, path blocked, not enough materials, and [not enough fuel](Fuel-en.md). Interface previews judge by connected area, and don't lock devices or do full pathfinding. The server rechecks on submit, and the Rust scheduler advances according to the pathfinding budget.

| Operation | `a` | `b` | `n` |
| --- | --- | --- | --- |
| `CAN_WORK`, `WORK_STATUS` | Local work name in this package | Optional station ID as decimal string | Hearthling ID; the first returns 0 or 1, the second returns the specific status |
| `START_WORK` | Local work name in this package | Optional station ID as decimal string | Hearthling ID in this town; at most one work command per person in the same callback |
| `CANCEL_WORK` | Local work name in this package | | Hearthling ID; must match the work being done |
| `WORK_PRODUCT` | Item key or URI | | Extra base yield; only usable in the work completion callback |
| `TAKE` | Item key or URI | | Positive integer quantity; deducts physical items that can be picked up |
| `CHANGE_GOLD` | | | Positive adds, negative deducts; the balance must stay within the `u32` range |
| `AWARD_XP` | | | Positive integer base experience for the selected hearthling; goes through multipliers, numeric patches and the normal leveling process |
| `UNLOCK_RECIPE` | Recipe ID | | Only allows learning manually unlocked recipes of this kingdom that haven't been learned yet |
| `ENQUEUE_CRAFT` | Full alias of the production job | Unlocked recipe ID | Fixed number of crafting batches; respects this town's queue capacity and existing batch limits |
| `TOWN_BULLETIN` | Title | Body | Only visible to the current town |
| `AFTER` | Local timer name in this package | Optional callback text | Delay in simulation steps, at least 1 step |
| `CANCEL_TIMER` | Local timer name in this package | Optional matching text; empty matches all | 0 |

Work requires the hearthling to be idle or resting by the fire, to have job work turned on, and not to be sent out, changing jobs, under alert, in a conversation or holding goods to deliver. `CAN_WORK` only judges engine conditions. On the server, separately check custom costs, cooldowns, player parameters and job progression conditions. `remote: true` is required for clients to call the corresponding `action`. `CITIZEN`, `CAMP`, `GONG` and `SEASON` are limited to `owner = 0`.

- Write operations returning 1 means queued; business conditions not met returns 0; parameter errors return `INVALID`. If any of `TAKE`, `CHANGE_GOLD`, `AWARD_XP`, `WORK_PRODUCT`, starting or cancelling work, queueing orders and unlocking isn't approved, the host discards the whole group of commands from this callback. For expected conditional branches, check the balance, eligibility or unlock status first, then submit write operations.
- `stock` and `gold` deduct costs staged in the same callback. Other gameplay changes are visible after the callback commits successfully. Place orders for newly learned recipes in the next callback. Supplies from `DROP` only count toward inventory after they land.
- Returning `ERROR` discards commands from this call that haven't been committed yet. It doesn't undo previous callbacks, work time already passed, or files the DLL wrote itself. Materials deducted yourself when starting work aren't automatically returned after an interruption. The example uses `inputs` to let the engine handle ingredient handover and returns.
- Timers save the full ID, `owner`, `actor` and text. When due, `subject` is the scheduled text; if empty, the timer Def's `subject` is used. Cancelling only affects pending schedules of the same package, same town and same trigger object. Due callbacks of the same batch that have already been taken out still run.

For arranging animations, movement and settlement step by step, see [work steps](WorkSteps-en.md). For casting skills, querying statuses and handling combat notifications, see the [combat API](Combat-en.md).

## Medicine quality

An item's `entity_data.stonehearth:consumable` can use `consumable_qualities` to specify restore amounts for normal, fine, excellent and masterwork quality in order. The array has at most four entries. If the array is omitted, every quality uses the top-level values. Missing grades or `null` use the nearest lower valid grade. After the grade is chosen, fields that aren't filled in inherit the top-level values; an explicitly filled `0` stays zero.

```json
{
  "script": "stonehearth:consumables:scripts:heal_target",
  "health_healed": 20,
  "guts_healed": 1,
  "consumable_qualities": [null, {"health_healed": 35}, {"health_healed": 60, "guts_healed": 0}]
}
```

In the example, fine medicine restores 35 health or 1 Resolve; excellent and masterwork medicine only restore 60 health. Health and Resolve are settled as one or the other depending on whether the patient is downed. If the top-level values aren't written, health defaults to 0, Resolve defaults to 1 for `heal_target` and 0 for other scripts. Choosing medicine from inventory, estimating effect and settlement use the physical item's quality.

## Event parameters

Identifiers can be used for `subject` filtering. Events tied to a specific town fill in `owner`. Only subscribed events are delivered to DLLs.

| `target` | Fields |
| --- | --- |
| `work` | `subject` is the job alias, `actor` is the hearthling ID, `level` is the job level, `input` is the work time in steps declared by the main work, `args[0]` is the station ID or 0, `args[1]` is the total number of ingredient pieces actually delivered, `args[2]` of 1 means automatically assigned, `args[3]` is the last step index |
| `work_step` | `subject` is the step ID, `actor` is the hearthling ID, `input` is this step's work time; `args` as above, with the index being the current step |
| `work_planner` | Runs per town every two seconds of simulation time; `subject` is the configured job alias or empty, `input` is the number of matching hearthlings in this town, `actor` is 0 |
| `citizen_level_up`, `citizen_promoted`, `craft_completed` | `subject` is the job alias, `actor` is the ID of the person involved, `level` is the job level when the event happened |
| `crop_harvested` | `subject` is the crop URI, `owner` is the town that owns the farm, `actor` is the harvester's ID; if sent out, the harvester can belong to another town |
| Finished items of `craft_completed` | `args[2]` equal to 1 means there is a physical item. `args[0]` is the selectable physical item ID; 0 means no usable ID. `args[1]` is the item index in the current catalog. Dispatched once per finished item |
| `building_placed`, `building_completed`, `furniture_built` | `owner` is the owning town; `actor` is the building or furniture ID. When it turns into another entity such as a sapling, selecting the furniture may fail |
| `component_changed` | `subject` is the full component name, `actor` is the entity ID, `args[0]` is the entity kind, `input` is the change type |
| `gear_equipped` | `subject` is the URI of the worn item; `actor` is the hearthling ID |
| `cleric_healed` | `actor` is the ID of the one healed; `input` is the actual amount restored; `args[0]` is whether it came from an aura |
| `town_tier_up`, `town_alert_toggled` | The first provides the new tier in `level`; the second provides the alert on/off state in `input` |
| `shop_traded` | `subject` is `buy` or `sell`; `input` is whether this operation succeeded. `actor` is the visit ID; `args` contains the quantity, total amount and item index; see [merchants and requests](Encounters-en.md) |
| `quest_accepted`, `quest_completed`, `quest_failed` | `actor` is the quest ID; on completion, `input` is whether it's an epic quest. Story prompts with no corresponding quest may provide ID 0 |
| `weather_changed` | `subject` is the weather translation key; `input` is the weather index |

Changing work identifiers, order, job requirements, minimum level, work time, station or inputs and outputs changes the work catalog. Loading saves and hot reloading the world check the catalog, to prevent work in progress from pointing to a different handler. In multiplayer, every end needs to use the same definitions, mod order and DLLs.

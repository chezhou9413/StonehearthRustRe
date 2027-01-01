# Core Gameplay Definitions and Mod Events

Original Chinese document: [Mod-事件规则与脚本.md](Mod-事件规则与脚本.md)

The base gameplay lives in [sh_core](../assets/core/manifest.json), and player mods live in `mods/<命名空间>/manifest.json`. The base game loads `stonehearth`, `sh_core`, `rayyas_children` and `northern_alliance` in that order, then loads player mods. To extend the base game, declare `"dependencies": ["sh_core"]` in your own manifest, and leave the original package files alone.

Pure-data extensions use `aliases`, `mixintos`, `overrides` and `event_rules`. Custom handlers provide a DLL path and a JSON binding table under `native` in the manifest. Simulation operations are confirmed by the host or the dedicated server; UI is drawn on the client.

To develop native extensions, start with the [SDK manual](../ModSDK/README-en.md). The [gunner example](../ModSDK/gunner/README-en.md) shows how jobs, recipes, animations, combat and the character panel work together.

## Core definitions

| Identifier | What can be adjusted |
| --- | --- |
| [`sh_core:resources`](../assets/core/data/defs/resources.json) | Item short keys, entity URIs and ordering. Entity models, attributes and categories come from the corresponding entity definitions. Keep the four basic keys `wood`, `stone`, `berry` and `fiber` |
| [`sh_core:hauling`](../assets/core/data/defs/hauling.json) | The radius for picking up items along the way, the number of follow-up pickup steps, four scoring weights, and the priority ranges for two kinds of targets. Weights are non-negative and add up to more than zero; they are normalized at load time. Ranges satisfy `0 ≤ 下限 ≤ 上限 ≤ 1` |
| [`sh_core:workshop`](../assets/core/data/defs/workshop.json) | Collaborative recipes unlocked when a geomancer takes the job, the crafting level bonus, the guild bonus quality table, the number of game minutes to wait for a storage slot, and the output-box distance factor |
| [`sh_core:building`](../assets/core/data/defs/building.json) | Default building materials, walls, roofs, common doors and windows, wall heights and fixture categories for the three kingdoms. Each kingdom's `door` and `window` must point to a placeable entity in the door and window catalogs respectively. `door` is also used to automatically open the front door. The four wall-height options are between 2 and 10 cells, and the default must be one of the options. Fixtures are indexed by their category in the entity catalog |
| [`sh_core:construction`](../assets/core/data/defs/construction.json) | The construction volume each worker is responsible for, and the threshold for starting to reserve work spots exclusively. Both fields must be positive integers |
| [`sh_core:treasure`](../assets/core/data/defs/treasure.json) | The currency item, the rainbow lucky pot, the loot scatter radius, and the encounter files for each camp |
| [`sh_core:building_monitor`](../assets/core/data/defs/building_monitor.json) | The number of seconds a site must stay blocked before waiting, the missing-material effect and the blocked-path effect. Icons and sounds are displayed or played by the client |
| [`sh_core:building_completion`](../assets/core/data/defs/building_completion.json) | Gathering range, celebration conditions, the pool of animations, walking range, and the pace at which temporary supports are removed. Hosts and clients validate these definitions |
| [`sh_core:settlement_events`](../assets/core/data/settlement_events.json) | Add or replace events through `nodes`. IDs are unique across all packages. `bulletin`, `trader` and `encounter` can be triggered by date, town population, net worth, tier, prerequisite events or choices |

## Building brushes and templates

Modify `mixintos` through `stonehearth:build:brushes`. Each building part is first grouped by material tag, for example `wood resource`. Within a group, `colors` uses hexadecimal color values as keys, and `patterns` uses brush identifiers pointing to voxel models as keys. The interface lists solid colors first, then patterns. Several colors can share the same `ordinal`; the order follows the order declared in the file. When a patch overrides an entry with the same name, it keeps its original position; new entries are appended in patch order; keys created separately by native definition patches come after that, sorted by key name.

| Building part | Palette merge order |
| --- | --- |
| Walls | `wall`, `always_available` |
| Columns | `column`, `always_available` |
| Blocks and stairs | `voxel`, `always_available` |
| Floors and roads | `voxel`, `always_available`, patterns in `pattern` |
| Roofs | `roof`; flat-roof brushes have `type` set to `flat` |

Floors, columns, blocks and stairs use the first slot of the palette for the kingdom's default building material. Walls and roofs use the brushes specified in `sh_core:building`. Please give patterns models and preview icons that can be resolved. In multiplayer, brush order, material assignment and roof types are checked; clients are allowed to use different languages and interface icons.

`stonehearth/data/constants.json` in `constants.building.templates.RECENTLY_USED` controls how many recently used templates are recorded. The default is 5; set it to 0 to turn recording off.

## Construction job assignment

`sh_core:construction` in `voxels_per_worker` defaults to 8. The number of cells left in a construction block's current section, divided by this value and rounded up, gives the number of worker slots. Hearthlings who are fetching materials also take up a slot. `reserve_stand_at` defaults to 16. When this number of cells is reached, workers on the same block each reserve a standing spot.

Under `stonehearth/data/constants.json` in `constants`, `building.build_rate` decides how many cells can be laid per round, and `building.build_height` decides the height of each construction section. Both tables use `TIER_1`, `TIER_2` and `TIER_3` for town tiers. `construction.MAX_DEFAULT_MULTI_BLOCK_DISTANCE` sets the radius for continuous laying on the same level. Hammer-swing duration is calculated from the animation and speed of the character's `work` effect. Hosts and clients validate these construction parameters.

### Construction sounds and dust

In `stonehearth/data/rigs/entities/humans/effects/work.json` in `tracks`, the `sound_effect` track and particle tracks with `cubemitter` trigger at their own `start_time`. The unit is milliseconds; if omitted, they trigger at the start of the animation. Any time given must be non-negative. Tracks whose time is longer than a single hammer swing won't trigger.

In the original package, both `sound` and `dust` start at 150 milliseconds. If you only change `dust.start_time` to 180, the hammer sound still plays at 150 milliseconds and the dust appears 30 milliseconds later. A particle's `end_time` is measured from the start of the animation, so when you adjust the start time, take the emission duration into account as well. When the simulation is paused or waiting for a work spot, trigger times that haven't been reached also wait.

At load time, notifications at the same time point are merged, and both players in multiplayer validate the merged timeline. Hot reloading reloads the construction sound tracks and particle definitions and clears particles that are already playing. In multiplayer, if the timeline changes, you need to leave the multiplayer game before applying it.

### Site warnings

If a site still needs a building material and there is none of that material on the ground or in containers in this town, the `material_effect` is shown. Materials that workers have reserved or are carrying are subtracted from that site's needs. The original package's missing-material warning has no sound.

If a work spot stays unreachable and the project makes no progress, the client waits `blocked_seconds` real seconds and then shows `blocked_effect`. The default is 30, and it must be a positive integer. While work is stopped, the same blocked path is only reported once. The timer restarts when construction progress changes or the path is restored. Saves don't record the client's timer.

Both effects read `unit_status_effect` and `backgroundMap` from `albedoMap`. Textures must match the size of the activity-marker atlas, which is 67 × 67 pixels in the original package. The background uses the town color, and the foreground keeps its own color. The optional `sound_effect` uses the scene's sound-track settings and only triggers when a site in your town enters the warning state. Hot reloading refreshes both textures and sound tracks.

### Completion and removing supports

You can modify `mixintos` with `PATCH_DEF` or with `sh_core:building_completion` from a load-time DLL. At startup or reload, Rust reads and validates the definition and calculates animation durations; then the simulation side arranges for hearthlings to gather and leave.

| Field | Default and behavior |
| --- | --- |
| `min_plan_nodes`, `min_game_hours` | A celebration only happens if there are more than 10 work steps and more than 6 game hours have passed since work started. Every construction plan includes a workshop check |
| `nearby_margin`, `gather_radius` | The building's area is expanded outward by 2 cells to invite idle hearthlings from this town. A gathering point is chosen on outdoor ground connected to the hearthlings, and positions 4 to 15 cells from the gathering point are assigned |
| `gather_timeout_seconds`, `celebration_seconds` | The unveiling happens as soon as everyone arrives, waiting at most 30 real seconds. After the unveiling, the celebration lasts at most 7 real seconds |
| `rounds`, `walk_radius` | Up to 3 rounds per person; after playing an animation, they try to walk to an outdoor spot 4 to 20 cells from the gathering point. The slow-walk multiplier comes from `stonehearth:buffs:celebrating` in `modifiers.speed.multiply` |
| `emotes` | Drawn from the seven animations listed in the core definition. You can remove entries or repeat them to adjust the odds; keep at least one. Animation files and speeds come from the character effect definitions |
| `support_interval_ms`, `supports_per_batch` | On completion and demolition, at most 10 temporary ladders and 10 sets of scaffolding are removed every 100 milliseconds. On completion, it waits for hearthlings who still depend on them to leave |

Both pairs of radii are horizontal distances including the endpoints; the inner and outer radii are non-negative, and the inner one must not be larger than the outer one. Timings, round counts and removal batch sizes must be positive. The duration and step-count thresholds can be set to 0.

## Furniture actions

Patch `components` under `stonehearth:entity_forms` of the furniture's root entity. In normal mode, the table below decides which actions are available. Omitting a field is the same as `false`; placement, ownership, occupancy and inventory limits still apply as usual.

| Field | Effect when set to `true` |
| --- | --- |
| `hide_placement_ui` | Turns off independent placement, moving and packing up. Fixtures inside building templates are still handled by the design and construction process |
| `hide_move_ui` | Disables moving |
| `hide_undeploy_ui` | Disables packing up into storage |

These fields are read into Rust after definitions are merged. The interface and the host use the same action restrictions. Packing up and moving use the usual hearthling job assignment, pathfinding, reservation and hauling processes.

## Building materials and workshops

The four building material types share the mount path `stonehearth/data/resource_constants.json`. Templates, quotes, material delivery and demolition refunds use the same `stacks` value. Existing blueprints use cell counts for each material type, and the interface converts them into pieces based on the enabled definitions.

| Field | Meaning |
| --- | --- |
| `default_resource` | Must be found in the item catalog. It is the default item for demolition refunds, automatic orders and material recognition; substitutes with matching material tags can also be used for construction |
| `name` | The name used in building cost details and "waiting for materials" messages; supports localization entries |
| `stacks` | How many cells one piece of material can build; building materials allow 1 to 65536, and at most 65535 cells can remain |
| `auto_queue_crafter_job` | Optional. References a job alias supported by the current engine. Construction automatically orders this material only if that job has an unlocked recipe whose first product is `default_resource` |
| `icon`, `builder_icon`, `builder_icon_hover` | Used for cost display, material selection, and hovering over material selection, respectively |
| `builder_sound_uri` | The sound played when drawing walls, floors or stairs on the sketch |

Use the JSON below as a `stonehearth/data/resource_constants.json` patch on `mixintos`; one set of clay bricks can build 90 cells.

```json
{"resources":{"clay_brick resource":{"stacks":90}}}
```

On each hammer swing, Rust takes the smallest of three values: this round's build limit, the number of cells that can be built, and the number of cells available in the worker's hands. For example, if a worker has 2 cells of leftover material and this round's animation can lay at most 6 cells, this swing lays at most 2 cells, even if other workers nearby are carrying clay bricks. When leftovers move to another work spot or go into storage, they keep the original item, quality, crafter and remaining cell count.

Automatic ordering adds fixed-quantity orders based on the total needs of a single blueprint. The number of material cells divided by `stacks`, rounded up, gives the number of batches. In the example above, 181 cells of clay bricks means 3 batches, and 3 batches are still added even if the warehouse has stock, deliveries are under way, or orders already exist. If the recipe produces 2 pieces per batch, 6 pieces will be made in the end. Players can turn off automatic ordering at construction start in the game settings; existing orders continue. Changing `stacks` only affects later whole-piece conversions; leftovers already recorded are counted by their actual cell count.

Building fixtures are matched to orderable items by the recipe's first product. Blueprints place orders separately by item and quality, one batch per piece, and orders don't specify the output quality. When installing, normal quality and unspecified quality can use finished items of any quality, giving priority to reserving stock for sites under construction that specify fine, excellent or masterwork quality. Even after its order is finished, a high-quality fixture may still have to wait for a finished item of the matching quality.

### Workshop parameters

Crafters accepting orders, pathfinding, crafting and delivering are settled by Rust. Constants use the mount path `stonehearth/data/constants.json`; extensions can adjust them with static patches or DLL definition callbacks.

| Definition location | How it's used |
| --- | --- |
| `constants.crafting.DEFAULT_MAX_CRAFT_ORDERS` | The manual order limit, counted separately for each town and each job; default 200. Construction requests can still queue orders |
| `constants.crafting.SEARCH_FOR_INGREDIENTS_TIMEOUT` and `RECONSIDER_ORDERS_COOLDOWN` | The time limit for looking for ingredients, and the recheck interval after the whole queue is blocked. The original values are `45m+5m` and `30m+5m`; the part after the plus sign is the maximum random variation |
| `constants.crafting.GAME_TIME_PER_EFFORT` and `secs_per_work_unit` | If a recipe has `effort`, time is calculated from the workload and the hearthling's state. If it only has `work_units`, time is calculated from the animation duration, preferring the recipe's `work_effect`, then the job's `crafter.work_effect` |
| `constants.crafting.ITEM_QUALITY_CHANCES` and `sh_core:workshop` in `guild_quality_chances` | Normal towns and towns with the guild bonus each use one table. Each row corresponds to one level, and each entry is a quality number and a probability. Each row starts at normal quality 1, the numbers increase, the highest is 4, and the probabilities add up to 1. To replace a whole table, use `mixintypes` to specify `override` |
| `sh_core:workshop` in `level_quality_bonus` and `constants.attribute_effects.INSPIRATION_QUALITY_CHANCE_MODIFIER` | First multiplied by how many levels the crafter is above the recipe, then the inspiration bonus is added to each grade above normal |
| `sh_core:workshop` and `delivery_wait_minutes` in `output_box_distance_factor` | The number of game minutes to wait when no reachable storage slot is found, and the distance multiplier used when output boxes take part in choosing a location. The default wait is 2 minutes, and output boxes are compared at half their distance |
| `sh_core:workshop` in `geomancer_unlocks` | The recipe IDs unlocked for this town when a geomancer takes the job, in the format job short key plus recipe short key, for example `mason:golem_parts`. Recipes that are already unlocked won't be revoked if the table changes |

Golems are explicitly registered in `sh_core:resources`, so even if the entity is in the monster catalog, it can be a recipe product, inventory item and trade reward. Entries marked `"golem": true` must have a placeable model, a positive integer health value and a supported starting job. The entity's `stonehearth:job.initial_job` uses `stonehearth:jobs:npc:harvester`, `stonehearth:jobs:npc:miner` or `stonehearth:jobs:npc:restocker`, which do gathering and farm harvesting, mining, and hauling respectively. Task assignment and handing over physical items are done by Rust.

If an entity's `stonehearth:item_placement_limit.tag` is `golem`, it takes up a golem slot. The geomancer reads the last `level_data` talent obtained from the current kingdom's `increase_max_golems`; its `max_num_golems` is the total number of slots that geomancer provides. Values from different tiers of the same person don't add up. Reward-version stone bugs don't have this limit.

Summoning stones declare `stonehearth:placement.tag` as `summon_stone` in their entity data, and declare ground placement and inventory models in `stonehearth:entity_forms`. Landmarks can put `stonehearth:landmark.landmark` on the preview entity. Rule-based plots read `size` and `tag` or `is_mimic`. Model landmarks read `brush`, the optional `brush_mask`, the uniform scale factor `scale`, the three-axis offset `translation` and the multiple-of-90-degree `rotation`. The color table uses `stonehearth:landmark_blocks`. RGB values not registered in the color table are kept as appearance, preferably using the base material specified by the mask, or dirt if there is no base material.

An entity color's `loot_bag` can point to a single entity, or use a single-group, single-roll tree table like `stonehearth:loot_bag:temperate:tree_random`. Each position picks one candidate by `weight`, then checks `placement_chance`. A numeric `facing` turns along with the brush direction, and `random` picks one of the four right-angle directions. `force_iconic` specifies the dropped item. `fill_voxel_with_water` and `fill_voxel_with_low_water` decide the initial water level of that cell. Currently supported are harvestable plants, registered decorations and resources; hostile units, special story entities and complex multi-group landmark loot tables are not fully supported yet.

Landmark plants read `stonehearth:resource_node` or `stonehearth:renewable_resource_node`. Fixed products and extra drops from `resource_loot_table.entries` are settled separately. Each group reads `num_rolls.min` and `num_rolls.max`, and each roll picks one entry by weight. An empty URI means no extra product. The species catalog is determined by a stable ordering of entity colors and candidate URIs; changing the catalog affects saves and multiplayer validation.

During loading, the client and server compile brushes into local cells grouped by material; placement, turning and casting use the same coordinates. The multiplayer definition summary includes geomancy parameters, generated cells and water/stone references. Continuous laying is decided by `stonehearth:terrain_patch` or `terrain_tag`, `mimic_tag` and `max_blocks` of `interval`. `max_blocks` counts positions checked; going around obstacles also uses up one position.

To make crafters wait one more minute, merge `sh_core:workshop` into `{"delivery_wait_minutes":3}`. To set the manual order limit to 100, merge `stonehearth/data/constants.json` into `{"constants":{"crafting":{"DEFAULT_MAX_CRAFT_ORDERS":100}}}`.

## Treasure chests and lucky pots

Register the scene model and collision area in the item catalog. The entity's command list must include `stonehearth:commands:open_loot`, and it must have `stonehearth:loot_drops.entries`. These entities are placed by landmarks, weather or camps, and can't be built or moved like normal furniture. `sh_core:treasure` in `currency` specifies the item credited directly, `lucky_pot` specifies the rainbow lucky pot, and `scatter` gives the lower and upper bounds of the scatter radius.

Each reward group runs independently. `roll_type` defaults to `some_of`, which picks one entry each time by `weight`, with replacement. `each_of` gives all items in the group each time. `num_rolls` on groups and entries specifies the number of rolls and the quantity of a single entry respectively; it can be an integer or a range with `min` and `max`, and defaults to 1 if omitted. An empty URI means no prize. Setting an entry's `type` to `bag` nests a reward bag. Item references and circular references are checked at load time.

The keys in `camps` correspond to the five existing camp events. Camp-creation events read the offset, angle and piece file from `create_camp_info.pieces.loot_chest`. Post-battle events with `on_clear` read the position and reward from `script_info.data`. Normal pieces use the item's own loot table; the special tables in `loot_chests` pick the highest `net_worth_threshold` reached, based on the town's net worth at spawn time. Camp keys, thresholds and chest URIs are stored in the catalog validation info; changing the drop contents of an existing tier doesn't change that tier's identifier.

## Starting supplies and positions

Modify [sh_core:embark](../assets/core/data/defs/embark.json) to adjust standing positions and drop ranges after the banner is planted. Coordinates are horizontal offsets relative to the banner, and radii are ranges of cell counts including both ends.

| Field | Usage |
| --- | --- |
| `citizen_offsets` | Fill in `[x, z]` in roster order. Extra party members, or hearthlings whose original spot is blocked, find another empty spot nearby |
| `citizen_radius` | Preferred range for backup standing positions, default 3 to 7 cells. Planned positions must not exceed the maximum radius |
| `starting_resource_count` | Number of the kingdom's basic raw materials; each person carries one in roster order first, and extras are placed on the ground |
| `pack_radius` | Landing range for starting supplies and expedition cargo, default 0 to 5 cells |
| `gift_radius` | Distribution range for town-founding and hearth gifts, default 1 to 3 cells |

Talismans and raw materials are still resolved from `starting_talisman` and `starting_resource` in the kingdom's population definition. Starting packs are read from the corresponding `data/loadouts/loadouts.json`; both items and gold use `content` in `amount`, ordered by `ordinal`. Supply packs and gift tables take part in multiplayer validation.

## Town choices and trials

You can use static patches to modify nodes that are already part of a campaign under the corresponding kingdom's `data/gm/campaigns/town_progression/arcs/trigger/town_progression/encounters/`. At load time they are matched by the campaign's kingdom condition; each of the three kingdoms has three hearth routes and three monument routes.

- `town_founding` in `hearth_choice`, `shrine_choice` and `town_upgrade_choice_info.choices` controls the option text, images and `sort_order`. Keep the original option keys; changing the display order doesn't change their reward IDs.
- `town_founding_food_donation` in `donation_dialog_info` supports `loot_table`, `donation_gold`, `expiration_timeout`, and accept or decline options. Only `accept` sends goods. The hearth preview draws supplies directly from `hearth_foreshadow_gift` in `donation_info.loot_table`.
- `delay_before_hearth_choice` in `wait_for_requirements_met_info` controls the minimum days, minimum net worth and `recheck_delay`. The recheck period supports a single duration or a base duration plus a random range, such as `9h + 3h`.
- The `out_edge` of hearth and monument options points to a quest. Modify `delivery_quest_info.requirements` to adjust happiness, gold held or trade volume, job level, net worth, quality, items and placed facilities. Each route has at most one quality requirement, ranging from 1 to 4. A trial's `give_material` currently supports `prepared_food`, and `give_item` must reference an item that can be sold; both require `keep_items` to be true.
- An upgrade node's `town_upgrade_info` provides the decree and the facility replacement relationship. A tier-3 quest's `placed_item.uri` must match `old_facility_uri`. Upgrade conditions, invitation periods and facility references take part in multiplayer validation. The required quantities are recorded when a trial is accepted, so finish or abandon trials in progress before adjusting trial definitions.

## Changing definitions at load time

In the native Def binding table, declare a `definition` target. The handler reads the merged target JSON from `subject`, then submits a single object with `PATCH_DEF`.

## Harvest rewards using only JSON

Declare the rule file in `mods/garden_bonus/manifest.json`. This example only depends on crops and items the project already has.

```json
{
  "info": { "name": "田园奖励", "namespace": "garden_bonus", "version": 1 },
  "event_rules": "file(data/event_rules.json)"
}
```

Put an array in `data/event_rules.json` in the same mod. For every five cells of carrots harvested, a basket of berries is placed near the fifth cell.

```json
[
  {
    "id": "carrot_bonus",
    "event": "crop_harvested",
    "crop": "carrot",
    "every": 5,
    "resource": "berry",
    "count": 1
  }
]
```

| Field | Rules |
| --- | --- |
| `id` | Unique within the same mod, not empty, and contains no colon. Saves store progress by namespace and this ID; renaming it starts a new progress record |
| `event` | `harvest_complete` (wild harvesting), `crop_grown` (crop matured), `crop_harvested` (farm harvest), `building_completed` (building finished), `furniture_built` (furniture built), `item_crafted` (crafting finished), or one of the settlement events in the table below |
| `crop` | Optional. Only used for the two crop events. If omitted, all crops are counted together |
| `every` | An integer greater than zero. 1 means it triggers every time |
| `resource` | A registered item short key or full URI |
| `count` | 1 to 24 items placed each time |

The same rule accumulates across the whole world, and all towns share the progress. The trigger location comes from the event, and rules are settled in mod load order and file order. If there's no usable empty ground nearby, the number actually placed is recorded. Event rules currently only support extra drops.

| Settlement event | When it counts | Drop location |
| --- | --- | --- |
| `enemy_defeated` | Once for each enemy defeated | Where the enemy fell |
| `town_tier_up` | When a player successfully holds a town promotion ceremony | Near the promoted town's campfire |

Resource names and conditions are checked during loading. If one rule can't be parsed, the other entries in the same file aren't loaded either. You can see the number of active rules under "Rules and Patches" in the mod manager, and errors on the diagnostics page.

## Runtime counters and progress

DLL event callbacks use `GET`, `SET`, `PUT_TEXT` and `AFTER`. Counters and text are synchronized with saves and multiplayer snapshots, and timers are restored by the authoritative side. Keys with the same name in different packages are isolated automatically. World changes that were queued are applied after the callback succeeds. Native Windows DLLs have the same system permissions as the game, so only load content you trust.

## Enabling and updating mods

"Keep core only" keeps the base game and the two kingdoms' definitions. If startup fails, pressing `C` temporarily uses the same combination, and `mods_config.json` on disk stays unchanged. Community examples need to be enabled manually. Please only put trusted content in the project's `mods/` folder. After a load order has been saved, newly discovered packages are listed on the disabled side. If reading the config fails, the error message gives the file path and the reason.

Clicking "Rescan" only refreshes the list on disk and the draft. Generating an example mod also only puts it into the draft. In the manager, check dependency diagnostics and adjust the enabled order, then click "Save and hot reload". If applying fails, the previous configuration is kept.

## Restoring mod order from a save

1. Open the load window from the main menu, select a save, and click "Mod list" or "View mod differences".
2. Compare the save with your local version to see which mods are not installed, not enabled, in a different order, or additionally enabled. Missing packages must be installed locally first; then click "Rescan".
3. Click "Load mod draft" and check the list in the manager. The draft is arranged in the save's order, and mods that are additionally enabled locally are moved to the disabled side. Packages with different versions use the local version. Adjust as needed, then save and hot reload.
4. Close the manager to return to the save list, select the original save and load it. Differences can be viewed in-game; renumbering items or crops requires returning to the main menu first.

The list only records mod namespaces, declared versions and order; it doesn't contain local paths, DLLs or assets. Even when lists match, you still need to check the content actually loaded on each end. See [Saves and multiplayer](../ModSDK/README-en.md#saves-and-multiplayer).

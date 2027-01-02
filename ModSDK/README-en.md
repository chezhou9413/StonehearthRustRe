# Stonehearth Rust Mod Development Manual

Original Chinese document: [README.md](README.md)

This manual is for Windows x64 mod developers. The core gameplay package is in `assets/core`, and extensions go in `mods/<命名空间>`. The engine first loads the original resource package `stonehearth` and the core gameplay package `sh_core`, then loads extensions according to dependencies and player settings.

The mod manifest's `info.version` can be a version string (such as `"0.1.0"`) or an integer. Mod Manager, saves, and multiplayer checks all use this value. When publishing, make sure it matches the version number of the download package.

To add translations for manifests, items, jobs, quests, and DLL panels, see [Localization dictionaries and dynamic messages](Localization-en.md). Both Gunner and Valley Foundry include Simplified Chinese and English dictionaries.

The [API 14 development guide](API14-en.md) describes fixed simulation steps, terrain queries, riding pathfinding, animation sampling rates, and rapid-fire weapons. The [API 13 development guide](API13-en.md) covers data patches, Rust callbacks, the offline data workbench, and accompanying examples. Keep old format 14 towns on their matching version.

## Gunner example

1. Open "Mod Manager" from the main menu and click "Create Gunner Example". If `mods/gunner` already exists, the generator refuses to overwrite it.
2. After checking where it came from, tick "Trust this mod's native code", then save and hot reload. Create a new map, have a level 1 blacksmith make a Copper Sparrow handgun, and have a level 2 footman change job to gunner.
3. Open the character details to see the damage, range, armor piercing and shooting record of the equipped firearm. You can turn on Hold Breath manually, or let the gunner decide when to use it.

See the [gunner usage guide](gunner/README-en.md), [equipment preview](gunner/preview.png), [manifest](gunner/manifest.json), [DLL binding table](gunner/data/native.json) and [Rust source](gunner/src/lib.rs).

**Trust is recorded per namespace.** DLLs, source patches and self-built toolchains can all run code with the current user's permissions; there is no sandbox. Check the source before installing, updating or replacing a package with one of the same name. To replace a DLL, first close all processes using it. Don't use saves or multiplayer sync as a way to distribute binaries.

## Choosing an extension method

| What the author needs | Where to start | When it takes effect |
| --- | --- | --- |
| Items, jobs, recipes, story, resources, translations, balance | `aliases`, `mixintos`, `overrides`, JSON rules | On load or reload |
| Extend building materials, palettes, cells per piece and site material use | [Building materials and brushes](BuildingMaterials-en.md) | Compiled at load time; construction is settled cell by cell |
| Generate definitions from merged results | `definition` binding and `PATCH_DEF` | After static content is merged, before Rust builds indexes |
| Rewrite values and behaviors that are open to mods | DLL prefix, skipping the original calculation, postfix | When the corresponding simulation operation happens |
| Story branches, world events, timers, player actions | DLL events and host commands | Single-player, host or dedicated server |
| Query this town's hearthlings, available materials and learned recipes, assign work and settle by results | [Gameplay API](Gameplay-en.md) | Windows are read-only; the simulation side executes |
| Combat skills, stacking statuses, damage patches, focus fire and combat panels | [Combat API](Combat-en.md) · [Gunner tactics panel](gunner/src/lib.rs) | Combat simulation, town tactics planning and player actions |
| Work steps, branches, loops, movement and interruption | [Work steps](WorkSteps-en.md) | When each step of the designated handler finishes |
| Job work priority, work hours, restocking, choosing workbenches per hearthling | [Automatic assignment and batch planning](Automation-en.md) | When the simulation side picks idle hearthlings |
| State and change events for hearthlings, buildings, furniture and individual items | [Component definitions and DLLs](Components-en.md) | Defaults load with definitions; writes are settled by the simulation side |
| Original menus, tabs, selection panel buttons, themes, and window overrides | [Interface definitions](Interface-en.md) · [Construction manual example](examples/town_notes/data/ui.json) | Merged at load time and rendered by the client |
| Windows, HUD, and panels for jobs, characters and selected entities | [UI API](UI-en.md) | When visible on the client |
| Other functions and private methods that have source code | [Source patches](SourcePatches-en.md) | When rebuilding a customized version |

Use JSON to define content, and native DLLs to write logic. The engine does not run Lua scripts from resource packs.

## Simulation and interaction APIs

The current API level is 14, and the entry point is `sh_mod_bind_v1`. Multi-recipe powered devices require `native.min_api = 3`, and map generation callbacks require 4. [In-world encounters](Encounters-en.md#in-world-encounters), crop unlocking, and [extendable water pipes](Water-en.md#extendable-water-pipes-and-sluice-gates) require 5. Seed selection commands and manual tending events for [planters](Planters-en.md) require 6. [Facility operations, titles, and reputation](Activities-en.md) require 7. [Playable races](Kingdoms-en.md#custom-races) and race-related numerical callbacks require 8. [Cross-map squads](Gameplay-en.md#cross-map-squads) and [3D viewports](UI-en.md#3d-viewports) require 9. [Background map simulation](Gameplay-en.md#background-map-simulation) requires 10. [Batch map layers](Gameplay-en.md#batch-map-layers) requires 11. [Embedded UI and panel events](Interface-en.md) require 12. [Equipment, combat pets, projectiles, embedded slots, world subtitles, and layered terrain](API13-en.md) use API 13. Data-only packages do not need a DLL. The save format is 15 and the multiplayer protocol is 47. When backing up a save, also copy the `.regions` directory with the same name. Create new maps using the same versions of the client, server, and mods. See the [ACE migration checklist](ACE-Roadmap-en.md) for the specific migration scope.

Existing jobs can also act as crafters. Add `crafter.recipe_list`, `stonehearth:task_groups:crafting` and `xp_rewards.craft_level_N` for each crafting level to the job definition, and workshops, order queues and restocking will use the merged recipe list. Kingdom-specific jobs can each provide their own recipe list.

| Area | Definitions and operations |
| --- | --- |
| Production | [Station fuel and batches](Fuel-en.md) · [Mechanical networks, shared storage and automatic processing](Mechanical-en.md) |
| Hearthlings and squads | [Needs and drinks](Needs-en.md) · [Equipment preferences and patrols](Patrol-en.md) · [Map picking](UI-en.md#map-picking) |
| Ecology | [Kingdoms and war beasts](Kingdoms-en.md) · [Registering biomes](Biomes-en.md) · [Map options and generation callbacks](MapGeneration-en.md) · [Animals and animal husbandry](Animals-en.md) · [Irrigation, pumps, and gates](Water-en.md) |
| Town | [Merchants, stalls and story requests](Encounters-en.md) · [Placement conditions, models and effects](Fixtures-en.md) |

**The Valley Foundry example** ships with the SDK in [examples/foundry](examples/foundry/manifest.json) and isn't loaded by default. Copy the whole folder to `mods/foundry`, enable it and create a new world, and you can choose the Bluestone Valley. Blacksmiths make crucibles from stone, burn wood into charcoal in the forge, and from level 4 smelt steel from iron ingots and charcoal in the crucible. Keep coal lumps on hand for haulers to restock fuel. The example reuses base-game models and text entries, and doesn't include ACE assets or code.

The **Reedfolk of Reedwick example** is located in [examples/reedfolk](examples/reedfolk/README-en.md). Once enabled, you can choose Reedwick when starting a game to experience its racial appearances, jobs, farming, copper smelting, and combat skills. The package includes original voxel models and Chinese and English dictionaries.

## Creating your own package

Pick the parts you need from the [gunner](gunner) folder and copy them to `mods/my_pack`. Change the namespace in the manifest, along with identifiers across files and absolute resource paths, to your own namespace. Use forward slashes for all paths. Pure-data content doesn't need `native` or a `bin` folder.

[Jobs and equipment](gunner/jobs/gunner.json) reference the starting main-hand item with a namespace alias, and [weapons](gunner/entities/sparrow/weapon.json) reference neighboring files with `file(...)`. Use the [recipe index](gunner/data/recipes.json) to add a separate category to the blacksmith, which lets you keep the other recipes of the base workshop.

The [native definitions](gunner/data/native.json) are an array, and each record's `id` must include the package's namespace. The same method of a DLL can be bound to several different Defs. To filter by item, recipe or job, you can write `subject`. If left out, it matches all operations of that target. Parameters are always four floating-point numbers.

## Load order and conflicts

- `info.dependencies` in the manifest lists packages that must exist and load first. `load_after` and `load_before` set the order when both are enabled. `incompatible_with` marks packages that can't be used together. Fill in mod namespaces. When there is no dependency relationship, the order the player arranged in the mod manager is preferred.
- `stonehearth` and `sh_core` are always first. Other packages load in topological order. When static `overrides` compete, the one loaded later wins, and the manager shows a notice. `mixintos` are merged in order.
- For `before` and `after` on the same target and same phase, fill in the full patch ID. Explicit constraints take priority. Prefix and event `priority` go from high to low; postfix goes from low to high. Within the same priority, ordering follows the final package order, then declaration order within the package. Optional references that aren't installed create no constraints. Prerequisite packages should be written separately in `dependencies`.
- A prefix can modify `input`. If it returns `SKIP`, that patch provides `result`, and later prefixes and the original calculation are stopped; all matching postfixes can still read `SKIPPED` and modify `result`. A normal return is `CONTINUE`. Duplicate IDs, ordering across targets or phases, and circular dependencies cause loading to be refused.
- Check the actual binding order on the native extensions page of the mod manager. The configuration is saved in `mods_config.json` in the game root and contains `active_order`, `disabled` and `trusted_native`. The dedicated server reads the same structure. Only mark packages as trusted after confirming where they come from.

## Native entry point

In `native` of the [mod manifest](gunner/manifest.json), specify `library`, `defs` and `min_api`. The first two point to the DLL and the binding table respectively, with paths relative to the mod folder. Set `min_api` to the lowest API level the mod was written for. The host checks this value before loading the DLL.

- **Rust** uses the `handlers!` macro from [sh_mod_api](sh_mod_api/src/lib.rs). The API level is in `API_LEVEL`.
- **C, C++ and other languages** export `sh_mod_bind_v1` as described in the [C header](include/sh_mod.h), returning a handler based on the call frame size and the UTF-8 method name. The API level is in `SH_API_LEVEL`.
- **Installation** uses folder packages, with dependency libraries placed next to the main DLL. For the build and replacement process, see the [gunner example](gunner/README-en.md#rebuilding).

### Calling convention

- `Call`'s `id` is the Def ID, and `subject` is the target name, the merged JSON or submitted text. `owner`, `actor`, `pos`, `tick`, `level` and `args` are provided depending on the entry point, and are zero when not provided. `params` comes from the Def.
- Strings are read by their UTF-8 byte length. You must not keep pointers to the frame, context, strings or callbacks, and must not use them across threads. You must not let panics or exceptions from other languages cross the C boundary. Numeric callbacks have no interface for writing to the world and may be called from different threads.
- If a callback returns `ERROR`, the host discards any world commands from that call that haven't been committed yet. Native crashes, external file writes and a plugin's own global state can't be rolled back. Don't store progress across saves in DLL global variables.

### Numeric targets

| target | subject | Rules |
| --- | --- | --- |
| `job_allowed` | Full alias of the target job | 1 allows and 0 denies. A positive return value means allowed. `args[0]` is the race index in the current catalog. Not called for constructs or for jobs excluded by the visitor job list |
| `citizen_attribute` | Race identifier | Initial attributes at the start of the game or on immigration, including racial bonuses. `args[0]` is 0 for Mind, 1 for Body, and 2 for Spirit. The result is rounded to an integer from 1 to 6 |
| `experience` | Full alias of the current job | Experience credited this time |
| `career_threshold` | Full alias of the current job | Starting threshold; the core postfix adds the per-level increment and cumulative levels |
| `promotion` | Full alias of the target job | Required prerequisite level; `args[0]` is the hearthling's existing level |
| `attack_damage` | Full job alias of the attacking hearthling | Damage to the enemy; `args` are enemy ID, health before the hit, damage type, maximum health |
| `damage` | Full job alias of the injured hearthling | Damage this time; `args[0]` is current health |
| `craft_time` | Full recipe ID | The prefix receives the recipe workload or base duration; the postfix receives the converted crafting duration |
| `craft_yield` | Product URI | Adjusts the quantity of this product in this batch |
| `mining_yield` | Mineral target identifier | Adjusts the number of units produced this time |

These entry points must set `phase` to `prefix` or `postfix`. Other entry points default to `event`.

### Definitions, events and commands

- `definition` uses `subject` to specify the definition to modify. The callback receives the merged JSON and can call `send(PATCH_DEF, 补丁对象文本, "", 0)` once. Later patches can read earlier results. Use `read_string("命名空间:别名")` to read other merged definitions, and `read_string(":aliases")` to get the sorted aliases.
- The [combat API](Combat-en.md) provides `combat_planner`, `combat_hit`, `skill_cast` and `status_changed`. Work definitions can specify a [`work_step` handler](WorkSteps-en.md) to control the next step.
- World events are `world_init`, `day_start`, `day_phase`, `slow_tick`, `harvest_complete`, `item_delivered`, `crop_planted`, `crop_grown`, `crop_harvested`, `farm_water_changed`, `building_placed`, `building_completed`, `furniture_built`, `season_changed`, `citizen_promoted`, `craft_completed`, `craft_batch_completed`, `need_changed`, `component_changed` and `work_planner`. When a world is restored, `world_init` carries `LOADED`, to avoid handing out starting rewards again. The low-frequency callback fires once every two seconds of simulation time.
- `story` is used by story nodes with `{"type":"native","handler":"命名空间:处理器"}`. `timer` is scheduled by `AFTER` and stores the full handler ID. Buttons and forms use `action`.
- `send(op, a, b, n)` returns an integer; invalid parameters return `INVALID`. Local keys in this package don't need a namespace. Empty parameters in the table below are passed as an empty string or 0 respectively.

| op | a | b | n |
| --- | --- | --- | --- |
| `GET`, `SET` | Counter key | | Value to write |
| `PUT_TEXT` | Text key | Text | |
| `QUERY` | Query name | Optional item key | |
| `AFTER` | Local timer key in the same package | Optional callback text | Delay in simulation steps, at least 1 step |
| `NOTIFY`, `BULLETIN` | Title | Body | |
| `DROP` | Item key or URI | | Quantity to give, 1 to 65535 |
| `CITIZEN` | Name | Role | |
| `SEASON` | Season key | | |
| `CAMP` | Camp type | Name | |
| `GONG` | | | |
| `LOG` | Body | | Level, 0 for info |

Supported query names are `citizens`, `farms`, `buildings`, `completed`, `day`, `hour`, `season`, `gold`, `tier`, `worth`, `morale`, `inventory`, `resources`, `crops` and `recipes`. Counters and persistent text are synchronized with saves and the multiplayer world, so never store private information there.

## Custom jobs

See the [job index](gunner/data/jobs.json), [job definition](gunner/jobs/gunner.json) and [recipe list](gunner/data/recipes.json). Add `stonehearth:jobs:index` to `jobs` in `本包:jobs:短名`, and point `description` at the manifest alias. You can inherit animations, equipment, tools and task groups from existing jobs. Custom recipes use the full job alias plus the recipe key, to avoid orders getting mixed up when two authors use the same short name.

Base jobs can be overridden separately by different kingdoms; across kingdoms, the same job should keep the same crafter and combat types. The number of jobs is determined by the actual catalog. Job slots, queues and level tables are allocated according to the catalog. Adding jobs increases the progress storage for each hearthling. Existing task groups can be reused. Declare the job, station, ingredients, products, work time and settlement entry point in `work`. The engine finds supply sources, fetches materials one by one, delivers them and carries out the work. Replacing the underlying pathfinding algorithm or choreographing arbitrary AI steps yourself still requires source extensions.

## Workshop animations

A job's `crafter.work_effect` specifies the default animation, and a recipe's `work_effect` can override it individually. Short names for humanoid effects, manifest aliases, and paths with package names are supported. For example, write `"work_effect": "my_pack:effects:stir"` in a recipe and make `"effects:stir"` point to `"file(data/rigs/entities/humans/effects/stir.json)"` under the manifest's `aliases`. An effect file can be written as follows.

```json
{
  "tracks": {
    "animation": {"type": "animation_effect", "animation": "stir.json", "loop": true, "speed": 1.2},
    "spoon": {"type": "attach_item_effect", "item_in_slot": "mainhand", "bone": "mainHand"},
    "bowl": {"type": "attach_item_effect", "item": "my_pack:tools:bowl", "bone": "offHand"},
    "sound": {"type": "sound_effect", "track": "my_pack:sounds:stir", "start_time": 250},
    "steam": {"type": "cubemitter", "bone": "carry", "cubemitter": "/my_pack/data/horde/particles/steam.cubemitter.json", "loop": true}
  }
}
```

Humanoid animation files go in the `animations/male` and `animations/female` directories, which are siblings of `effects`. A bare file name is first looked up under that skeleton, then in the base game's humanoid directory and its mod overrides. You can also enter a full path or alias in `animation` so both body types share a clip. Non-humanoid skeletons retain their job animations. Animation speed only controls visuals and synchronized audio; recipe duration is determined by the crafting rules.

Props can use `item` to specify an entity with a default model, or use `item_in_slot` to select `mainhand` or `offhand`. A prop's `start_time` and `end_time` are milliseconds within a single loop. If the end time is zero, the prop remains visible until the loop ends. A sound effect's `track` can reference a single audio alias, and also supports `one_of` with `items`. Particles follow the work animation according to `bone`. Interrupting work or switching orders removes the previous props and particles.

## Letting stations process on their own

Drying, fermenting and aging can use ordinary workshop recipes directly. In an existing recipe, specify a fixed device `workshop` and add `unattended_times`. The fragment below shows a recipe that needs two drying stages.

```json
{
  "workshop": "my_pack:drying_rack",
  "unattended_times": ["1d+6h", "3d+4h"],
  "effort": 30
}
```

Each stage is a game duration, with units `d`, `h`, `m` or `s`. For example, `32h` waits a fixed 32 hours, and `1d+6h` waits one day plus an independently rolled 0 to 6 hours. The array must not be empty, and the stages add up in order. In the example, the station processes on its own for 96 to 106 hours, and the crafter still needs to finish up according to `effort`. Recipes that don't need to wait leave this field out.

The crafter can leave once all the ingredients are in place. Each batch occupies the original station exclusively and keeps its reserved fuel; other free stations can still take orders in parallel. Waiting advances with the game clock, and loading a save keeps the due time already decided for this batch. While the workshop is paused, the device still processes on schedule; after assignment resumes, a crafter of the same job who meets the level requirement finishes up.

Each stage chooses its duration once at the beginning and automatically proceeds to the next stage when finished. You can replace a stage's string with an object, for example `{"evolve_time":"2d+6h","seasons":{"winter":{"evolve_time_multiplier":1.5}},"cold":{"evolve_time_multiplier":1.2}}`. You can also specify multipliers in the same format in `biomes`, using biome URIs as keys. Duration multipliers for seasons, biomes, and cold weather are multiplied together; undeclared multipliers are 1. Weather uses the game's existing cold-weather check, which applies to snow, sunny snow, and blizzards. Environmental changes only recalculate the remaining work.

Ingredients are locked from the time they are added until processing actually finishes. Canceling midway or removing the equipment releases the workstation and returns the ingredients on the original due date. Crafters prioritize batches that are ready, and materials, fuel, output, experience, and `craft_batch_completed` are processed as for normal work orders. Waiting through multiple stages or switching workers does not trigger additional completion events.

Each `produces` entry can use `count` and `max_count` to specify an inclusive yield range. For example, `{"item":"my_pack:tea","count":5,"max_count":7}` delivers 5 to 7 items per batch. Production planning uses the minimum quantity. The actual quantity is chosen once when finishing, and yield patches are then applied.

## Logs and diagnostics

In definition, numeric patch, event, work and UI callbacks, Rust can call `unsafe { f.log(LOG_WARN, "缺少工坊材料") }`. Available levels are `LOG_INFO`, `LOG_WARN`, `LOG_ERROR` and `LOG_DEBUG`. The C API passes levels like `SH_LOG_INFO` as the integer argument of `SH_LOG`.

The host records the full binding identifier. Press F11 to open the log window, where you can filter by DLL and identifier. You can open `logs/Player.log` from the system settings. The dedicated server writes `logs/Server.log`. Logs from the previous run end in `.prev.log`. Avoid writing logs repeatedly in per-frame callbacks.

## Saves and multiplayer

The identifiers and types of extension jobs are checked against the save's catalog. In multiplayer, use matching clients and servers, and make sure the mod order, definitions, native DLLs and source patches are the same on every end.

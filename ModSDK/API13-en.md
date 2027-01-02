# Mod API 13 development guide

Original Chinese document: [API13.md](API13.md)

This SDK's entry point is still `sh_mod_bind_v1`. To use the DLL interfaces here, set `"native": { "library": "bin/my_mod.dll", "defs": "data/native.json", "min_api": 13 }` in the manifest. Replace the library name with your own build output. Data-only mods only need a manifest and definitions. Developer mode only affects debug commands; normal summoning, attributes, and interfaces do not require it.

## Your first data package

Place the following two files in the game directory. After enabling the mod named "小镇厨房" in Mod Manager, freshness and satiety effects use values from the quality table. The core definition `sh_core:modifiers` is already registered in the base game, and attributes that are not configured follow the standard rules.

`mods/town_kitchen/manifest.json`

```json
{
  "info": {
    "namespace": "town_kitchen",
    "name": "小镇厨房",
    "version": "1.0.0",
    "dependencies": ["sh_core"]
  },
  "mixintos": {
    "sh_core:modifiers": "file(data/food.json)"
  }
}
```

`mods/town_kitchen/data/food.json`

```json
{
  "quality": {
    "mixintypes": { "food_shelf_life": "override", "food_satiety": "override" },
    "food_shelf_life": [1, 1.15, 1.3, 1.45],
    "food_satiety": [1, 1.1, 1.2, 1.3]
  }
}
```

The quality levels are, in order, Common, Good, Excellent, and Masterwork. Objects are merged level by level, and arrays are appended by default. To replace the four-tier curve, recipe ingredients, or an entire unit list, declare `mixintypes` in the parent object containing the array. When multiple packages register `mod_units` or `map_ecology`, each package's entries are simply appended. Use `dependencies` to declare required content; `load_after` only specifies the order when both are enabled.

## Ready-made examples

Copy the selected example directory into the game's `mods`, preserving the structure of `mods/<命名空间>/manifest.json`. Do not put the entire SDK into `mods`. For packages containing DLLs, players must verify the source themselves and trust them. Clients and dedicated servers use the same packages, load order, and DLLs. We recommend starting a new game for examples involving world generation, unit catalogs, or equipment identity.

| Example | Starting point for reading the code | Dependencies and usage |
| --- | --- | --- |
| Gunner | [gunner](gunner/README-en.md) | Blacksmiths craft job-change weapons; shots use straight projectiles that lead the target |
| Inspector and creation panel | [sh_inspector](sh_inspector/src/lib.rs) | View catalogs and characters in normal mode; the host can create, edit, and place objects after enabling developer mode |
| Attribute probe | [api13_probe](api13_probe/src/lib.rs) | Records input and results on the first trigger; the panel shows call counts by target. Counts may be zero if the corresponding food or traps are absent |
| Progression and equipment | [sh_overhaul](sh_overhaul/data/modifiers.json) | Quality, affixes, jobs, preferences, raids, melee, and archery |
| Storage expansion | [sh_capacity](sh_capacity/manifest.json) | Selects public chests and cabinets to expand by material tags |
| Firearms and heavy crossbows | [sh_marksman](sh_marksman/manifest.json) | Requires `sh_overhaul`, `gunner`, and `stonehearth_ace` |
| Inside and outside town | [sh_banter](sh_banter/src/lib.rs) | Sends subtitles when activities change and short announcements when Hearthlings level up |
| Dragon whelp summoning | [sh_dragon_call](sh_dragon_call/src/lib.rs) | Requires an adapted version of ACE that registers the four types of dragon whelps. Select a whelp in the Hearthling panel and choose a point within 8 tiles; costs 3 gold pieces. Limited to 1 of each type per town |
| Layered caverns | [sh_caves](sh_caves/src/lib.rs) | Looks for cliffs with the required height difference when creating a map; does not force caves onto flat ground |
| Cave ecology | [sh_cave_wildlife](sh_cave_wildlife/data/biome.json) | Requires `sh_caves` and adapted versions of ACE, Swamp Goblins, Reedfolk, and the islands |
| Five-scene aquarium | [sh_aquarium](sh_aquarium/data/aquarium.json) | Requires adapted versions of the islands, ACE, and Reedfolk. Craft the aquarium at the Fisherman's workshop, then choose a scene for each instance after placing it |

The `cargo build --workspace --release --locked` in the SDK root can compile the Rust examples together. Copy each target DLL to the `native.library` path in its manifest. The examples in the game installer already include Windows x64 libraries. For other languages, refer to the [C header file](include/sh_mod.h). Callbacks, slices, and map pointers are only valid during the current call.

## Values and quality

Register `phase = prefix` or `postfix` according to the [API manual](README-en.md). You can filter by `subject` and sort using `before`, `after`, and `priority`. The postfix handler below increases Archer range by two tiles. See the [Rust SDK](sh_mod_api/src/lib.rs) for the entry point signature.

```json
[
  {
    "id": "my_mod:archer_range", "method": "range", "target": "attack_range",
    "phase": "postfix", "subject": "stonehearth:jobs:archer"
  }
]
```

```rust
use sh_mod_api::{Call, CONTINUE, handlers};

//结果只依赖当前输入，便于宿主缓存。
unsafe extern "C" fn range(ptr: *mut Call<'_>) -> i32 {
    let call = unsafe { &mut *ptr };
    if call.args[0] == 1.0 { call.result += 2.0; }
    CONTINUE
}
handlers!("range" => range);
```

| Binding target | Input, result, and units |
| --- | --- |
| `max_hp`, `move_speed` | Current maximum health or movement speed attribute. Maximum health is at least 1, and normal Hearthlings' final movement speed is still affected by mood and carried weight. `subject` is the job alias; `actor / owner / level` is the Hearthling, town, and job levels |
| `attack_speed` | Base speed multiplier; 1 is normal speed, limited to 0.05 to 100. The host then locks the action according to weapon timing or reloading time |
| `attack_range` | Tiles. The target radius for melee is calculated after this step |
| `armor_pierce` | Proportion of armor ignored, 0 to 1. Calculated separately from the number of targets penetrated |
| `food_shelf_life`, `food_satiety`, `food_buff_duration` | Multipliers for freshness duration, satiety value, and food effect duration |
| `gizmo_ammo`, `gizmo_damage`, `gizmo_range` | Multipliers for a trap's maximum uses, damage, and range |

The five Hearthling targets are cached by job, level, Hearthling, town, input, and ranged flag. For the last three combat targets, `args[0]` is 1 for ranged and 0 for melee. The six quality targets are compiled for applicable items at load time; `subject` is the item URI, and `args[0]` is the quality from 1 to 4. Callbacks may only depend on these inputs and must not drive values using counts, frame numbers, or current random numbers. The probe's counts are for display only.

The `args[0..4]` of `craft_time` contains, in order, the workbench instance ID (0 if there is no workstation), workstation duration multiplier, effective Body, and furniture preference efficiency bonus. Set the workstation component `stonehearth:workshop.crafting_time_modifier` to a positive number; 0.8 means 80% of the base duration. Recipes can set `required_kingdom` to restrict them to full kingdom identifiers. Workshops, automatic restocking, and ordering all filter by the owning town.

## Equipment and daily-life rules

All keys in the [full configuration](sh_overhaul/data/modifiers.json) are located in `sh_core:modifiers`.

- `quality` provides six quality curves with the corresponding names. `fixture_durability` provides four tiers of positive durability multipliers for defensive structures such as doors and windows.
- `storage` uses `factor` and `include_tags`, and accepts `exclude_tags`. Internal slots other than public chests and cabinets, supply boxes, output boxes, and pet food bowls are excluded. The container component `stonehearth:storage.decay_rate` takes a non-negative multiplier; 0 pauses spoilage. Food is processed according to its storage environment.
- `growth` groups entries by job alias. Beyond `after`, each level provides proportional growth according to `damage / health / speed / range`; 0.05 means 5% per level. Job definitions control the maximum through `max_level`. When adding levels, you still need to provide the corresponding experience and skill data.
- `affinity` configures the radius `radius` and game hours `hours`. `work` and `combat` take three relative increments for liked, loved, and hated; `reveal_dislikes` and `variants` control discovery and styles. `body_work_rate` is the efficiency bonus per point of effective Body.
- Each pool in `affixes` matches by `items` or by `slots` and `material_any`; `counts` contains four groups of minimum and maximum counts. Each `entries` entry specifies `kind / label / weight / ranges`, and entries with the same `group` are mutually exclusive. The four groups of value ranges use integers, and attributes are in points or percentage points. The item instance ID and the pool's `seed` determine the result; transferring, equipping, or unequipping does not change the affixes.
- Affix types are numbered from 1 for reading, in this order: `mind`, `body`, `spirit`, `attack`, `defense`, `speed`, `lifesteal`, `crit_chance`, `crit_damage`, `thorns`, `shield_defense`, `max_hp`, `shield_bash`, `courage`, `willpower`. Shield bash slow duration and amount are specified by `shield_bash.seconds / fraction`. Reflected damage uses `HIT_REFLECT` and does not trigger reflected damage again.
- `raids.peaceful / normal / hard` controls the raid size multiplier `count`, pacing `pace`, and spawn range `radius / padding`. Use `health / armor` to set difficulty multipliers. An individual unit's `difficulty` takes three sets of `health / weapon / armor` for Peaceful, Normal, and Hard.


## Units, combat pets, and summoning

Use `mixintos` to point to `sh_core:creature_combat`. The entities, actions, tuning, and costs below illustrate the fields; replace the test namespace with your own definitions.

```json
{
  "mod_units": [
    { "kind": "monster", "entity": "example:monsters:warden", "base": "stone_golem",
      "tuning": "example:data:warden", "weapon": "example:weapons:mace" },
    { "kind": "critter", "entity": "example:pets:wisp", "attack": true,
      "profile": "example:companion:wisp",
      "summon": { "action": "example:call", "item": "stonehearth:refined:gold_flakes",
                  "count": 3, "radius": 8, "limit": 1 } }
  ]
}
```

`entity` is globally unique. Models, skeletons, and animation tables come from the entity; use `variant / idle / run / name` to specify appearance and naming. A monster's `base` takes a registered combat prototype, and its weapon must resolve to a melee or ranged action. `tuning` provides attributes, equipment, and loot tables. Normal neutral creatures use `kind = critter`, and aquatic creatures use `aquatic = true`; aquatic creatures cannot be used for land combat pet pursuit. Combat pets can set `attack_clip` and `effects.attack`; the latter consists of an `source` effect path and an optional `bone` bone name. A monster's `effects` keys use the names of loaded melee actions.

Combat pet attributes are written separately to `sh_core:modifiers.companions`, with keys of `profile` or creature URIs. The same configuration can be reused by multiple creatures.

```json
{
  "companions": {
    "example:companion:wisp": {
      "motion": "fire_breath", "duration": 2.53, "contact": 1.15, "cooldown": 2.53,
      "aggro": 22, "chase": 40, "reach": 1.8, "body_radius": 0.7,
      "radius": 4, "targets": 12, "pierce": 0,
      "effect": { "kind": "burn", "seconds": 15, "base": 1, "growth": 0.07, "cap": 1.63 },
      "xp_per_kill": 50, "levels": [300, 600, 900, 1500, 2100, 2700, 3600, 4500, 5400],
      "health_growth": 0.1, "power_growth": 0.1, "armor_growth": 0.15
    }
  }
}
```

Actions can use `melee / bite / claws / chromatic_breath / fire_breath / ice_breath / nature_breath`. Effects can use `burn / poison / slow / vulnerable`. Enter damage as points per second, and slowing and vulnerability as decimal fractions. `levels` is the experience required for each level-up; nine thresholds correspond to ten levels. Area attacks lock onto the impact point and, at `contact` seconds, affect up to `targets` targets within the radius.

Send `SPAWN_UNIT` in the bound `action`, where `a` is the creature URI, `b` is `x,y,z`, and `n` is a friendly Hearthling ID. The host validates the action, cost, position, distance, line of sight, and living-unit limit before applying it. The radius is 1 to 32 tiles, and the living-unit limit is 1 to 64. Normal clients can only request actions that explicitly declare `remote = true`. See [Dragon whelp summoning](sh_dragon_call/src/lib.rs) for an example.

## Weapons, traps, and turrets

The `stonehearth:combat:weapon_data` in `entity_data` can configure a multi-target direct-fire weapon as follows. Turrets reference weapons in their own `stonehearth:equipment.items`, and `stonehearth:siege_weapon.max_uses` determines full ammunition capacity.

```json
{
  "entity_data": {
    "stonehearth:combat:weapon_data": {
      "base_ranged_damage": 400,
      "range": 110,
      "projectile_speed": 80,
      "pierce_targets": 10,
      "ammo_per_round": 1,
      "trajectory": {
        "mode": "direct", "lead": true, "falloff": 0.95,
        "stick_seconds": 12, "embed": 0.25
      }
    }
  }
}
```

- `mode` can be `tracking / direct / low / high`. The default is tracking. `low` can calculate gravity from projectile speed; `high` requires positive gravity. `angle_deg` ranges from 5 to 85 degrees, and `lead` enables leading the target. Collisions are processed by the simulation in path order.
- `pierce_targets` ranges from 1 to 32, and the value set on the weapon takes priority. Above 1, the default tracking behavior changes to direct fire. `falloff` is the proportion of damage retained after penetration. `stick_seconds` ranges from 0 to 120 seconds, and `embed` from 0 to 3 tiles.
- Arrow rain towers set `"volley": {"count":30,"spread":5,"angle_deg":60,"gravity":25}` in the weapon data. Each volley fires 1 to 64 arrows, and `ammo_per_round` is the consumption for the entire volley. Multi-projectile and multi-target devices consume 1 per volley by default.
- `trajectory.tempo` and `body_rate` control animation speed. A positive `reload_seconds` specifies the base reload cycle. `damage_per_body`, `armor_per_body`, `armor_bonus`, and `armor_threshold` control damage modifiers from Body and target armor; `pierce_override` ranges from 0 to 1. See the [heavy crossbow configuration](sh_marksman/data/crossbows.json).
- `sh_core:modifiers.melee_contact` specifies contact frames using lowercase, underscore-separated melee action names. Starting the attack and making contact share the same animation speed.

## Queries, embedded UI, and placement

`QUERY` can be `definition_stamp`, `mod_debug`, `monsters`, `creatures`, `fish`, `plants`, `camp_props`, or `landmarks`. Use `SELECT_NTH` to select an object by zero-based index, or `SELECT` to select by key or instance ID. A successful selection returns 1. `FIELD` returns `INVALID` if the attribute is missing. Read text through `read_string(":字段名")`. In the examples below, `N` starts at 0, `_x10` is an integer multiplied by ten, and `_pct` is a percentage.

| Selection method | Common fields |
| --- | --- |
| `SELECT, "item_preview", uri, quality` | Quality 1 to 4. `quality_worth / appeal_x10 / capacity / decay_rate_pct / time_modifier_pct / affix_min / affix_max` |
| `item / item_preview / object` | `atk_x10 / def_x10 / range_x10 / min_level / roles / recipes`, `:role/N`, `:producer/N`. Recipes are filtered by this town's unlocked content |
| Food, drinks, potions | `servings / satiety_x10 / shelf_min_hours / shelf_max_hours / food_buff_pct / drink_servings / drink_x10 / tonic_heal_x10` |
| `SELECT, "object", "", id` | `holder / quality / expires_minutes / affix_count / affix_kind_N / affix_value_N`, `:affix_N`, and `:affixes`. Only items with an instance identity can be queried by ID |
| `furniture` | `object / ammo / gizmo_ammo / gizmo_damage_x10 / gizmo_range_x10 / pierce_targets / volley / ammo_per_round` |
| `citizen` | The `n` of `gear_object` specifies the equipment slot. `effective_mind / effective_body / effective_spirit / move_speed_x10` reads the current three attributes and movement speed. `attack_speed_pct / attack_cooldown_ms / attack_range_x10 / armor_pierce_pct / work_bonus_pct / affinity_combat_pct / affinities` |
| `monster / creature / fish / plant / camp_prop / landmark` | Catalog entries can read `:name / :uri / :model` and similar fields. Creatures can read `:key`. A monster's `drops` gives the number of rows; the `n` of `drop_item / drop_min / drop_max / drop_chance_ppm` specifies a row |
| `wildlife / pet / livestock / visitor` | Use `QUERY, "actor_count", 类型, 0` to get the count. Filter by visibility and owning town, and read `id / moving / x / y / z` along with that type's growth, combat, and production information |
| `SELECT, "action_result", "", 0` | The `ok / id / count / tick` and `:message` of this mod's most recent creation, edit, rule, or summoning operation in this town |

The [inspector](sh_inspector/src) demonstrates seven insertion locations. Use [visibility](UI-en.md) to control whether the associated window appears automatically, is toggled manually, or hides its menu entry. Bind `target = ui` and `panel = inline`; `subject` uses `slot:citizen_header`, `slot:equipment`, `slot:morale`, `slot:workshop_output`, `slot:selection`, `slot:storage_hover`, or `slot:developer`, with multiple locations separated by `|`. Keep one non-empty `label`. At runtime, read `$slot / $kind / $recipe`; `Call.subject` passes the current content identifier, `actor` is the current object, `args[1]` is the quality, and `args[2]` is the item instance ID. Numbers that are not provided are 0.

- The `a` of `UI_GRID` is the control key; each line of `b` uses `键\t图标或模型\t标题\t品质\t角色`; `n` is 1 to 16 columns, with up to 128 rows at a time. Quality 0 does not draw a badge. Leave the character empty or set it to `drag / drop / both`. Clicking returns a one-based index, right-clicking returns a negative number, and dragging in returns `UI_GRID_DROP + 序号`; use `@控件键` to read the identifier of the dragged item. Items can only be dragged between controls in the same namespace.
- The `a` of `UI_PAGE` is the control key; `n` is a positive number of pages, and the control returns a zero-based page number. Use `UI_RESET` to reset the page number when the search changes.
- The `a` of `UI_PLACEMENT` is the short name of an action in the current package, and `b` is JSON, for example `{"kind":"furniture","uri":"my_mod:table","yaw":90,"repeat":true,"data":{"quality":3}}`. `n` is passed to the action unchanged. When the player clicks Confirm, Rotate, or Cancel, the map tool handles model positioning and validity messages. The action reads `kind / uri / cell / yaw / cancelled / data` from `Call.subject`. On cancellation, `cell` is empty. Placement only submits an intention; the action must check the input before submitting a simulation command.


## Debug commands and permissions

`UI_DEBUG` indicates that the local host has enabled developer mode, and `QUERY, "mod_debug"` can recheck this within an action. The following operations must be submitted from `action`; the host checks permissions both when queuing and when executing. Remote players and dedicated servers do not receive debug permissions. Each action submits only one such command. A return value of 1 means the command was accepted; the execution result is provided by `action_result`.

| Command | Parameters |
| --- | --- |
| `DEV_CREATE` | `a` is `item / furniture / monster / creature / fish / plant / landmark / camp_prop / citizen`; `b` is the creation parameters as JSON; `n` is 0 |
| `DEV_EDIT` | `a` is the field; `b` is numeric text or an array of the three attributes; `n` is a friendly Hearthling ID |
| `DEV_RULE` | `a` is the rule; `b` is empty; `n` is an integer value |
| `SPAWN_UNIT` | Uses normal summoning permissions with costs and limits, separate from the previous three commands; see the units section for details |

The `uri` of `DEV_CREATE` uses an identifier provided by the catalog or a creature key; `cell` is three integers; `yaw` allows 0, 90, 180, or 270 degrees. Set `citizen` to a job alias; no placement position needs to be passed. A single operation can create 1 to 99 items or pieces of furniture, 1 to 30 monsters, creatures, fish, or plants, and 1 of anything else. Monsters can add up to 32 rows of `[物品标识,品质,数量]` in `drops`, with 1 to 99 items per row and a total, including the spawned quantity, of no more than 1024 items.

```json
{
  "uri": "example:table", "cell": [50, 22, 80],
  "count": 1, "quality": 3, "yaw": 90
}
```

`stats` can be set to `hp / power / armor / speed_mult / attack_speed`. Combat pets can specify `level`, and monsters can specify `menace / pierce / courage / reward / raiding`. Set the `attributes` of `DEV_EDIT` to `[智力,体魄,精神]`. Individual entries can use `hp / max_hp / job_xp / job_level / happiness / morale_target / guts / food_energy / sleepiness / move_speed / weapon_atk / weapon_range / armor_def`.

`DEV_RULE` can use `damage_pct` (0 to 10000), `pierce_pct` (0 to 100), `free_craft / damage_numbers` (0 or 1), and `finish_mining` (1). Crafting without materials only affects production batches that have not collected materials; workstation, fuel, and gold requirements still apply. Turning off developer mode resets debug rules.

## Subtitles and notifications

`citizen_activity` and `hostile_activity` are sent when activities change. `subject` is the activity name; `input` is 1 for start and 0 for end; `actor / owner / pos` identifies the object, town, and location; `args[0]` is the associated object. Events can be dispatched by states such as `chat / listen / downed / rescued / pursue / flee`. See [Inside and outside town](sh_banter/src/lib.rs) for an example.

The `a` of `WORLD_TEXT` is text or `i18n(...)`, up to 384 UTF-8 bytes. `n` is the object to follow; 0 uses the event location or the `pos` in `b`. Leave `b` empty or pass up to 1024 bytes of JSON. You can enter an icon path within the package in `icon`. Duration is 100 to 15000 milliseconds. Cooldowns are separate by mod, object, town, and channel. Clients limit and lay out subtitles based on visibility, occlusion, and priority.

```json
{
  "ms": 2200, "color": [255, 235, 180], "priority": 2,
  "lift": 3.8, "channel": "warning", "cooldown_ms": 5000, "floating": false
}
```

For `SHORT_BULLETIN`, `a` is the title, `b` is the body, and `n` is 1 to 3600 seconds; 0 means 5 seconds. Banners and notification entries for the current town are cleared together when they expire. Use `sh_core:modifiers.title_notice_seconds` to set the duration of title notifications.

## Maps, models, and fishing

`map_spans` is called in batches after the main map's surface is calculated and before chunks are compressed and pathfinding data is built. An empty `subject` matches all biomes; otherwise it matches biome identifiers. Rust uses `call.map_spans()` to get `SpanMap`; `columns()` returns three read-only `bottom / surface / water` tables indexed by `x + z * width`. The same seed, settings, and coordinates must produce the same result. Coordinates are local to the current map; see `origin_x / origin_z` for the map origin. Use `append` to submit `MapSpan`. Do not retain pointers or modify host memory out of bounds.

- Both the floor tile `floor` and the ceiling tile `ceiling` are retained, with a clearance of at least 3 tiles. The floor must be above the bottom boundary. The ceiling is below the surface, or one tile above the surface to form an entrance. Stay at least two tiles from the map boundary, with at most eight layers per column and no overlaps. It must be possible to reach the outside through adjacent steps.
- `water` is the water surface height; 0 means no water. Bodies of water must be enclosed. When `floor_material / roof_material` is 0, the original material is retained; material IDs 2 to 17 or 20 to 26 can also be used. Set `reserved` to 0.
- When `habitat` is 0, no content is placed; 1 to 4 correspond to `dry / entrance / bank / underwater`. `sh_core:modifiers.map_ecology` uses `site / kind / uri / weight` and optional `biome`; `kind` supports `plant / creature / fish`. URIs for underwater fish use the identifier of the fish species' first stage. See [Caverns](sh_caves/src/lib.rs) and the [spawn table](sh_cave_wildlife/data/biome.json) for examples.
- A model's `color_map` and `material_map` map colors to materials. `render_material` file names can contain `transparent`, `transparent_with_depth_bloom`, `transparent_add_bloom`, `glowy`, `glowing`, `bright`, or `shiny`. The host handles transparency, depth, and model origins uniformly.
- `sh_core:modifiers.decorations` specifies `anchor`, `half_extent`, and up to 32 `themes` entries by furniture URI. Each theme contains `name / weight / layers` and can include a `bed` height table and a two-color gradient. Each layer specifies `models / count / size / altitude / motion / speed / glow`, and `motion` can use `fixed / sway / swim / patrol`. Each theme has up to 128 decoration instances. Themes and movement are derived deterministically from the furniture ID and do not count toward wildlife limits.
- When the `bank_radius` in `activity_defs.fishing` is 1 to 8, it binds to shoreside furniture that this package can install. `rod = true` uses three animation stages: casting, waiting, and reeling in. See the [fishing configuration](Activities-en.md). `bank_radius = 0` retains the placement method for dual-model fishing equipment.

## Offline data workbench

Run `ModSDK\tools\sh_workbench.exe` in the installation directory, then open `ModSDK\数据工作台.html` yourself when it finishes. Use `--root` to specify the game directory and `--output` to specify the HTML file. The generator only reads enabled packages, dictionaries, aliases, overrides, and static mixins; it does not execute mod DLLs. It does not save player settings. To update the catalog, regenerate the page.

Search by name, URI, or path, and filter by source and type. Expand the definition sources to see the merge order. After making changes, check the differences and loading diagnostics on the right, choose an unused namespace, and export a ZIP. The archive contains `mods/<命名空间>/manifest.json`, difference files, and Chinese dictionaries generated as needed. Original files are not changed. The workbench checks the types, ranges, and catalog references of editable fields; for rules spanning multiple systems, the complete validation performed when the host loads the content takes precedence.

## Saves and multiplayer

Uses save format 15 and multiplayer protocol 47. Format 14 saves or older modified saves cannot be loaded directly into this build. Create a new town and keep the original saves and their matching version. When backing up, also keep the `.regions` directory with the same name.

Every new save records the item catalog. When compatible items are added later, existing entries are first created in the save's original order, and new entries are then appended. Existing items, equipment slots, affix pools, and unit identities cannot be silently replaced. If an old entry is missing or its content is incompatible, check the mod using the URI in the error. Conflicts cannot be resolved by editing the global ordering file or skipping digests. In multiplayer, clients negotiate the order using the host's catalog, then continue by comparing the complete catalog and content digests.

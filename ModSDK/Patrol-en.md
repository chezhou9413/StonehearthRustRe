# Equipment Preferences and Squad Patrols

Original Chinese document: [Patrol.md](Patrol.md)

Besides the [combat API](Combat-en.md), API 2 opens up automatic outfit-change priorities and squad duty routes. Settings are only submitted in gameplay callbacks on the authoritative side. Clients can send requests through [UI actions](UI-en.md); all queries only show data for the town the executor belongs to.

## Hearthling equipment preferences

First select a hearthling in this town, and use `f.send(GEAR_PRIORITY, 物品标识, "", 优先级)` to set a preference. The C constant is `SH_GEAR_PRIORITY`. The priority is an integer from −32768 to 32767, default 0. Setting it to 0 again clears that entry. Several items can use the same priority, for example setting all crossbows to 10. If several mods change the same entry, the last submitted value wins.

- Only registered equipment can be set. Whether it can actually be picked up is still limited by job, level, the job's starting equipment, locked slots and two-handed weapons. Golems don't accept settings.
- Candidates for the same slot are chosen by priority, equipment level, quality and distance. Raising a preference can replace ordinary equipment with a higher equipment level. With the same preference and equipment level, equipment won't be swapped back and forth just for quality. Negative values lower the ranking; an empty slot may still pick it.
- When settings change, outfit-change reservations in progress are cancelled and items are chosen again. Preferences don't create equipment directly and don't affect other hearthlings.

After selecting a hearthling, set `FIELD`'s field name to `gear_priority` or `gear_upgrade`, and put the item short key or full URI in the second text parameter. The first returns the current setting; the second returns whether that item currently meets the replacement conditions, without checking inventory or paths. `FIELD party` returns the squad index, or −1 if not in a squad.

## Seasonal outfits and temperature

Jobs can configure equipment preferences in `equipment_preferences`. Hearthlings are assigned choices on the equipment page, and the host reschedules collection after checking ownership and the role ID. Changing jobs restores the new job's default preferences. Place the following fields in the job description.

```json
{
  "equipment_preferences": {
    "default_role": "bow",
    "roles": {
      "bow": {"display_name": "弓手", "types": ["bow", "quiver_arrows"], "multiplier": 10},
      "crossbow": {"display_name": "弩手", "types": ["crossbow", "quiver_bolts"], "multiplier": 10}
    }
  }
}
```

Each job has up to 256 roles. Use `command` to reference command definitions with `display_name`. If an item's `stonehearth:equipment_piece.equipment_types` matches any of the types, its seasonally adjusted score is multiplied by the positive number `multiplier`; it is not multiplied repeatedly for each match. Explicit priority for an individual piece of equipment takes precedence over role scores. `FIELD equipment_role` returns zero-based indices; the default role is zero, and the others are sorted by identifier. The second text parameter of `FIELD gear_value` is the equipment identifier, and it returns the rounded current score from this job's candidate table.

Select a Hearthling in this town and use `FIELD equipment_role_count` to get the number of roles. Use `read_string(":equipment_role/0")` and `read_string(":equipment_role_label/0")` to read the first role's identifier and localized name respectively. Pass other indices to iterate through all roles. Call `f.send(SET_EQUIPMENT_ROLE, 角色标识, "", 0)` in a writable callback; the C constant is `SH_SET_EQUIPMENT_ROLE` (364). The host checks the role against the current job, synchronizes the operation with the equipment page, and retains individual priorities set by other mods through `GEAR_PRIORITY`.

Priest level perks can use `add_equipment_role_buffs`. Its `equipment_role_buffs` object uses role identifiers as keys and arrays of buff URIs as values. Each role can specify one `stonehearth:buff_scripts:aura` aura at the same level; the aura is replaced as the level increases, and after switching roles it takes effect according to the new role's first-pulse rules. Healing auras and active spellcasting are timed independently.

Friendly effects read `modifiers.muscle.add`; `rank` and `unique_in_category` control mutual exclusion between higher- and lower-level auras. When an aura's `script_info.target_enemies` is true, it instead affects enemies. On-hit effects must provide `icon`, `rank`, `duration`, `max_stacks`, and `remove_stacks_on_expire`. Each stack multiplies attack power by `modifiers.multiplicative_dmg_modifier.multiply` and adds a speed change according to `modifiers.speed.add`. Levels, ranges, stacks, and durations are all calculated by the simulation.

Main-hand melee weapons can specify an effect `uri` and a hit probability `chance` (0 to 1) under `entity_data.stonehearth:buffs.inflictable_debuffs.rebuked`. Effect definitions provide `rank`, `duration`, `icon`, as well as `courage.multiply` and `multiplicative_heal_received_modifier.multiply` in `modifiers`. Effects of the same tier refresh the duration, higher tiers replace lower ones, and lower tiers do not extend higher-tier effects. The target exclusion condition `cant_affect` matches by species identifier, and `cant_affect_siege` excludes siege targets.

In `stonehearth:equipment_piece`, `slot: "cape"` uses a separate cloak slot, leaving the accessory slot available for a quiver. Hooded tops can reference a negative-item-level head placeholder in `additional_equipment`. Hearthlings return conflicting hats and choose a hat again after removing the top.

`conditional_values.season` accepts four values: `spring`, `summer`, `autumn`, and `winter`; unspecified seasons count as zero. The item level plus the current season's value is used for sorting; if it falls below zero when the season changes, the item is returned. Attack, defense, and military strength are still calculated from the base equipment.

Referencing statuses in `injected_buffs` whose `category` is `weather_cold_resistance` or `weather_hot_resistance` can provide protection against cold or heat. The level `rank` is an integer from 1 to 127, and the highest level of each type is used. With a Hearthling selected, `FIELD cold_resist` and `FIELD heat_resist` return the two protection levels. `FIELD exposure` returns the current affected level: negative means cold, positive means hot, and zero means unaffected.

Weather definitions can enable temperature simulation through `sh_core:exposure`. In the following example, checks occur every 20 game minutes, and a stronger status is used outdoors at night.

```json
{
  "sh_core:exposure": {
    "interval": "20m",
    "town": "example:buffs:chilly",
    "outdoors": "example:buffs:cold",
    "outdoors_night": "example:buffs:freezing"
  }
}
```

Weather must declare at least one scope; configuring only the in-water status is allowed. If the nighttime outdoor status is omitted, the outdoor status is used; if the outdoor status is omitted, the town-wide status is used. Referenced statuses need to specify the `weather_cold`, `weather_hot`, or `weather_soaked` category, a level `rank`, and a duration `duration`. The same level refreshes the duration; a lower level cannot override a higher level of the same type. Protection equal to the status level grants immunity to cold or heat; being wet is independent of temperature resistance.

`npc` and `npc_night` declare normal and nighttime statuses for outdoor NPCs respectively, and the accompanying `npc_populations` is an array of faction names allowed to be affected. Monster tuning identifies factions by `sh_core:population` or the first segment of the tuning path; directly spawned entities use `sh_core:population`, and traveling merchants use the faction in the visitor definition. Statuses support duration, stacking, movement speed, and attack multiplier `multiplicative_dmg_modifier`. Stacking stops under a roof, and existing statuses expire naturally. Select a visible `hostile` to read `FIELD attack`, `FIELD exposure`, and `FIELD soaked`; selecting a Hearthling also allows reading `FIELD soaked`.

You can also declare `in_water`; Hearthlings use this status while swimming in deep water, and it is removed when they leave the water. No duration is needed. A bed's `stonehearth:mount.applied_buffs` can reference a status of category `sleeping_cover`, whose cold protection level applies only while the Hearthling is actually in bed. `FIELD water_exposure` and `FIELD heatstroke` return whether the Hearthling is currently affected by being soaked or by heatstroke respectively.

List food identifiers with `foods` in `combat_defs.statuses`; finishing one portion applies the corresponding status. `excludes` lists other status identifiers that prevent this status from taking effect. A status's `resident` supports `cold_resist` and `heat_resist` levels and the `heatstroke_resist` boolean. Food and clothing protection use the higher tier; damage reduction declared for hot meals as category `warm_meal` in `buff_modifiers` can stack with clothing.

Continuous exposure can stack up to `max_stacks`, with a default of one stack. Each time it expires, `remove_stacks_on_expire` stacks are removed; by default, all stacks are cleared at once. Multipliers from each stack are multiplied together, and additive values are summed. `additive_guts_subtraction_modifier.add` adjusts the Resolve lost when a Hearthling is downed.

High-temperature statuses can use `evolve_chance` and `buff_evolve` to point to higher-level `weather_heatstroke` statuses. Once the required number of stacks is reached, each weather update triggers probabilistically, with a probability from 0 to 1. Heatstroke statuses support setting `cannot_kill` to false; damage follows the normal downing and rescue rules. Items such as hats can inject the `weather_heatstroke_resistance` status. `FIELD exposure_stacks` returns the current number of accumulated stacks, and `FIELD heatstroke_resist` returns whether heatstroke can be prevented.

The low-temperature `buff_evolve` can reference the `wound_cold` wound. `effective_max_health_percent.add` determines the percentage of maximum health deducted per stack; positive health must remain after stacking to the maximum. Herbalists prioritize medicine whose `stonehearth:consumable.cures_conditions.wound_cold` is greater than or equal to the wound level. `FIELD cold_wound` returns the number of frostbite stacks.

`livestock` and `livestock_night` are for outdoor livestock and support `weather_cold`, `weather_hot`, and `weather_soaked`. Movement speed uses `speed`; breeding and wool regrowth durations use `reproduction_rate_multiplier` and `renewable_resource_rate_multiplier` respectively. Periodic damage supports fixed values and percentages of health.

The workshop definition `sh_core:workshop.equipment_quality_value` can set a score for each quality tier of equipment. Common quality is the first tier, and the quality score is added after the job preference multiplier. If not configured, quality only affects the ordering of candidates with equal scores.

`modifiers` supports the `multiply` coefficient of `speed`, `diligence`, `willpower`, `calorie_burn_multiplier`, and `drink_satiety_loss_multiplier`. Drinking need definitions must declare `"drink_satiety": true`. Periodic damage retains the non-lethal percentage mode of `stonehearth:buff_scripts:periodic_health_modification`. Set `is_percentage` and `cannot_kill` to true, and fill in `pulse`, a negative `health_change`, and `min_health`. The optional `pulse_immediately` specifies whether the first effect is applied immediately. `buff_modifiers` supports adjusting damage and minimum health according to the corresponding resistance status.

## Setting patrol routes

`f.send(PATROL_ROUTE, 路线文本, "", 小队下标)` submits a whole route. The C constant is `SH_PATROL_ROUTE`. The squad index is from 0 to 3, and the text is a JSON array of at most 4096 UTF-8 bytes. The example below has two ground waypoints and one flag; coordinates and entity IDs must come from the current map.

```json
[
  { "cell": [15, 7, 30] },
  { "furniture": 42 },
  { "cell": [20, 7, 21] }
]
```

An empty array `[]` restores the default patrol. A custom route must have 2 to 64 waypoints, and neighboring points can't be exactly the same.

- `cell` takes the integer coordinates of a cell that can be stood on, in the order X, Y, Z. Y is the height of the empty cell where the hearthling's feet are.
- `furniture` takes the ID of furniture in this town that is built, not packed up, not being moved and not demolished. Custom flags are allowed. The leader chooses a reachable neighboring cell as the target. Removing or moving a flag cancels the whole route.
- Custom routes apply during idle duty; alerts and explicit squad orders take priority. The leader leads the squad around the waypoints in array order, checking that all waypoints are connected at the start of each lap. If the path is broken, it enters a cooldown and keeps the configuration.
- The command returning 1 means a valid request was received. Out-of-range coordinates, invalid flags, format errors and so on reject all gameplay commands in that callback. When editing in a panel, only submit after confirming.

## Reading routes

Call `f.send(SELECT, "party", "", 小队下标)` to select a squad in this town. Use `read_string(":name")` to read the squad name, and `FIELD` to query the fields below.

| Field | Description |
| --- | --- |
| `index`, `leader` | Squad index, and the hearthling ID of the current patrol leader. The ID is 0 when there is no leader for now |
| `patrol_points` | Number of custom waypoints. The default patrol returns 0 |
| `patrol_x`, `patrol_y`, `patrol_z` | Pass the waypoint index starting from 0 as the integer parameter; returns the coordinates of the ground point or flag entity |
| `patrol_flag` | Pass the waypoint index as the integer parameter; returns the flag ID, or 0 for a ground point |

For example, `f.send(FIELD, "patrol_x", "", 1)` reads the X of the second waypoint. An out-of-range index returns `INVALID`. Routes and preferences are saved with the town and synced in multiplayer.

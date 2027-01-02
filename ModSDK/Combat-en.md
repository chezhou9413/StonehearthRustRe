# Combat Skills, Statuses and Tactics

Original Chinese document: [Combat.md](Combat.md)

[Copperwing Sentry · Gunner](gunner/README-en.md) shows a ranged main-hand weapon, combat specialties, a combat-record component and a character panel. The [combat definition](gunner/data/combat.json) provides Hold Breath, and the [DLL](gunner/src/lib.rs) reads the current weapon, records hits and kills, and adjusts damage for level-6 gunners.

## Ranged weapons

The [Echo double-shot](gunner/entities/echo/weapon.json) binds a skeletal animation through `entity_data` in `sh_core:ranged_attack`. A job's starting main-hand weapon uses a manifest alias registered in the item catalog. Upgrade weapons control pickup conditions through `roles`, `required_job_level` and `ilevel`.

| Field | Description |
| --- | --- |
| `animation` | Skeletal animation file, 30 frames per second. The first frame is used as the ready pose, and the last frame ends the shooting animation |
| `active_frames` | Lists all firing frames in ascending order; must be greater than 0 and no more than the animation length. A projectile is fired separately at each time point |
| `projectile` | Flying entity, specifying its own model, scale and continuous effect |
| `effect` | Sounds are scheduled by animation time; particles originate at each actual firing position |
| `impact` | Triggered when the projectile hits a target or terrain. Not played if the target has left or the projectile is invalid |
| `pierce` | Proportion of armor ignored, between 0 and 1, applied to the armor remaining after the job's armor piercing |

Base range, damage, projectile speed, firing offset and target height are in `stonehearth:combat:weapon_data`. The game uses the usual line-of-sight, shooting position, terrain collision and target defense checks.

## Turrets and traps

Placeable entities declare a gizmo through `components.stonehearth:siege_weapon`, and fill in `entity_data.stonehearth:item_placement_limit.tag` or `turret` in `trap`. Gizmos read range, damage and animation from the first weapon in `components.stonehearth:equipment.items`. The skeleton and default effects are still specified by the placed entity's `render_info.animation_table` and `effect_list.default`. Trap skeletons also need to provide `effects/used.json`.

Turrets read the weapon's `stonehearth:combat:weapon_data.projectile_uri`. It can point to a flying entity provided by a mod; that entity uses `model_variants.default.models`, `render_info.scale`, `mob.model_origin` and `effect_list.default` to specify the model, scale, origin and flight effect. The `attach_item_effect` track of the firing animation specifies the muzzle attachment point. When a projectile touches a target or terrain, the `stonehearth:combat:ranged_attacks` of the first `hit_effect` animation is played first; otherwise the field of the same name in the weapon data is used.

The fragment below can be used for existing traps. Single-use gizmos spend uses on successful hits and can't be repaired or resupplied. When used up, they free their footprint; if there is still a slot before deregistration and the same spot can still be placed on, the town reserves a physical item of the same model to rebuild it.

```json
{
  "components": {
    "stonehearth:siege_weapon": { "disposable": true, "max_uses": 1 }
  },
  "entity_data": {
    "stonehearth:item_placement_limit": { "tag": "trap", "default": 4 }
  }
}
```

For single-use gizmos, `default` is a required non-negative integer. Each town counts single-use turrets and single-use traps separately; items of the same kind share a count, based on the item limit of the current deployment request. Physical items waiting to be installed and blueprints already started also take up slots; moving only takes up one. Slots for ordinary gizmos are still provided by job specialties.

### Empty bases and loading

Use `load_gizmo` of [station work](Gameplay-en.md#stations-pathfinding-and-ingredients) to specify the turret after loading. Both the empty base and the turret must allow ground placement, have the same footprint, collision and zone origin, and neither can double as a storage container. The base has no attack animation, and the finished product must be a non-single-use turret. The same base can have several kinds of ammunition, and each finished product can only correspond to one kind of base.

```json
{
  "id": "example:load_bolts", "target": "work", "method": "load_bolts",
  "subject": "stonehearth:jobs:engineer", "label": "装填弩矢",
  "work": {
    "station": "example:empty_turret", "load_gizmo": "example:armed_turret",
    "inputs": [{"item": "example:bolt_box", "count": 1}],
    "ticks": 60, "animation": "fiddle", "auto": {"stage": "profession", "priority": 1}
  }
}
```

Bases also take up ordinary turret slots. The first time, specify the base ID through `START_WORK`. After the work finishes, it is loaded in place, keeping the entity ID, facing, quality and durability ratio. When ammunition runs out, it returns to an empty base. If the ID is omitted, only bases matching the last loaded model are chosen; work that declares `auto` can resupply automatically based on this. Repair only restores durability; loading always needs physical items.

### Hit statuses

`components.stonehearth:siege_weapon.hit_statuses` accepts full identifiers of the combat statuses below. Each `chance` is from 0 to 1. If `avoid_refresh` is true, the gizmo skips enemies that already have that status. `status_area` spreads hit statuses to enemies within a radius that are in line of sight; a positive integer `target_limit` can limit the number of secondary targets. Secondary targets are chosen by distance and entity ID, and each target rolls the chance independently. Area statuses don't copy direct damage and don't spend ammo again.

```json
{
  "hit_statuses": [{"status": "example:exposed", "chance": 0.8, "avoid_refresh": true}],
  "status_area": {"radius": 6, "target_limit": 3}
}
```

Traps and turrets also support `entity_data.stonehearth:buffs` in the animation's or weapon's `inflictable_debuffs.slow`. Fill in `uri` and `chance`; the status entity provides `icon`, `duration` and `modifiers.speed.multiply`. A speed cap of `max: 0` means rooted in place. A duration like `30m+20m` means a base of 30 minutes, plus up to 20 extra minutes. `modifiers.multiplicative_dmg_received_modifier.add` can take a non-negative damage-increase ratio. Setting the same status URI to `target_exclusion_buffs` in the gizmo's `true` makes it skip enemies already bound by that model.

## Writing combat definitions

Add `"combat_defs": "file(data/combat.json)"` at the top level of the manifest. Data packages can define effects and automatic skills on their own. If custom logic is needed, configure the [native entry point](README-en.md#native-entry-point) in the manifest. Both skill and status `id` values use this package's full identifier, and `label` takes the display name. Status references can use this package's local name or the full identifier of another package.

```json
{
  "statuses": [
    {
      "id": "example:exposed", "label": "破甲", "ticks": 120, "max_stacks": 3,
      "taken_pct": 8, "dealt_pct": -5, "pulse": {"interval": 40, "hp": -1}
    }
  ],
  "skills": [
    {
      "id": "example:cut", "label": "破甲斩", "job": "stonehearth:jobs:footman",
      "target": "enemy", "range": 3, "cooldown_ticks": 100, "recovery_ticks": 20,
      "attack_scale": 1.1, "pierce": 0.2, "apply": ["exposed"], "visual": "cleave",
      "ai": {"priority": 20, "aim": "current"}
    }
  ]
}
```

### Statuses

- `ticks` is the number of simulation steps it's active; `max_stacks` defaults to 1. Applying it again adds stacks and refreshes the duration, and records the last applier. It can still refresh at the cap; the time of the next pulse stays unchanged.
- Each stack's `dealt_pct` adjusts damage dealt, and `taken_pct` adjusts damage taken. Percentages in the same direction add up, the multipliers of the two directions are multiplied, and the minimum is zero. `silence: true` prevents using skills defined here; normal attacks can still be made.
- `pulse.interval` is a positive step length; `hp` and `hp_pct` are the health points and percentage of maximum health changed per stack. Positive heals, negative causes damage over time. Hearthlings can also use `sleepiness` and `sleepiness_pct` to adjust sleepiness. Each time, it's converted according to the current maximum and then the fixed points are added. At least one change amount must be non-zero.
- If `pulse.immediate` is true, it triggers once when first gained. Refreshing an existing status keeps the original pulse time. If a pulse falls exactly on the expiry step, it is still settled once. Healing doesn't revive downed units.
- A status's `resident` can optionally fill in [hearthling attribute modifiers](Needs-en.md#hearthling-attributes), which add up per stack and end automatically when removed or expired.

### Skills

| Field | Rules |
| --- | --- |
| `job`, `min_level` | Full job alias and minimum level. Extension jobs work the same way |
| `races` | Optional list of caster races; an empty list allows all races. See [Ringing Sweep](examples/reedfolk/data/combat.json) for an example |
| `target` | `enemy` hits visible enemies, `ally` chooses hearthlings in this town, `caster` is only the caster themselves |
| `range`, `radius` | The first is the maximum distance to the main target; the second is an optional splash radius. The main target checks line of sight; area effects check occlusion and faction from the center to secondary targets. Units that have stopped fighting and story subjects that can't be attacked directly are excluded |
| `cooldown_ticks`, `recovery_ticks` | The first limits when this unit can use this skill again; the second limits the next attack or cast. Both are positive integers |
| `damage`, `attack_scale`, `pierce` | Attack power is fixed damage plus the unit's attack power times the multiplier; armor is calculated on the remaining proportion. `pierce` is 0 to 1. Damage skills choose enemies |
| `heal`, `apply`, `remove` | Allies can recover health. Health is handled first, then the specified statuses are removed, then statuses are applied. Just changing statuses can also be a skill |
| `visual` | Optional `aim` (armed ready pose), `cast`, `impact`, `cleave`, `fire`, `slow`, `heal`; reuses the game's visuals. The visual type doesn't add the corresponding numeric effect |
| `ai` | If omitted, only cast by command. Automatic casting is tried when a hearthling enters combat and recovers the ability to act; if there's no suitable skill, the original combat logic is used |

Automatic skills are tried from highest to lowest `priority`; ties follow definition load order. `priority_from` can be `{"component":"record","field":"assault"}`; in that case the hearthling component value is used as the actual priority, and non-positive values disable it. `aim` supports the current enemy `current`, the nearest target `nearest` and the target with the lowest health ratio `weakest`. Ally skills choose among hearthlings in this town. `caster_hp_at_most` and `target_hp_at_most` use health percentages from 0 to 100. `avoid_refresh` can skip targets that already have all the statuses to be applied.

## DLL and interface

Below are the parameters of `send(op, a, b, n)`. C constants have an `SH_` prefix. Use `select_citizen` to select hearthlings, and `select_entity(ENTITY_HOSTILE, id)` to select visible enemies. Queries can run in the UI; writes are handled by single-player, the host or the dedicated server. Multiplayer interfaces submit operations with `UI_ACTION`, and the server confirms ownership and eligibility again.

| Operation | Selected object | `a` | `b` | `n` |
| --- | --- | --- | --- | --- |
| `SKILL_STATUS`, `CAST_SKILL` | Casting hearthling | Skill name | Empty | Target ID; 0 means the current enemy or self |
| `SKILL_WAIT` | Casting hearthling | Skill name | Empty | 0; returns cooldown steps remaining |
| `STATUS_STACKS`, `STATUS_WAIT` | Hearthling or enemy | Status name | Empty | 0; returns stacks or steps remaining; 0 if not active |
| `STATUS_APPLY`, `STATUS_REMOVE` | Hearthling or enemy | Status name in this package | Empty | ID of the applier in this town; 0 means unspecified |
| `COMBAT_FOCUS` | Hearthling in this town | Priority as integer string | Duration in steps as string | Visible enemy ID. Passing 0 cancels this package's suggestion; leave both strings empty |

`SKILL_STATUS` returns `SKILL_READY`, `SKILL_UNAVAILABLE`, `SKILL_ROLE`, `SKILL_COOLDOWN`, `SKILL_TARGET`, `SKILL_RANGE`, `SKILL_BLOCKED`, `SKILL_SILENCED` or `SKILL_RECOVERY`. Preview before issuing a command. A single callback can submit only one cast or work command for the same person. Writes returning 1 means queued successfully. If other commands kill the target first or change the casting conditions, the commit stage skips the invalid cast and records the reason.

| Catalog | How to read |
| --- | --- |
| Visible enemies | `QUERY hostiles` and `SELECT_NTH hostile`. Fields are `id hp max_hp armor x y z` and `:name` |
| Skills | `QUERY skills` and `SELECT_NTH skill`, or `SELECT skill` to select by identifier. Can read `:id :name :job :target` and `min_level range radius damage heal cooldown_ticks recovery_ticks automatic` |
| Statuses | `QUERY statuses` and `SELECT_NTH status`, or `SELECT status` to select by identifier. Can read `:id :name` and `ticks max_stacks dealt_pct taken_pct silence` |
| Hearthlings | `FIELD enemy` returns the current enemy in combat; `FIELD focus` returns the current focus-fire suggestion; returns 0 if there's no target |

## Events and numeric patches

- `combat_planner` runs once per town per second of simulation time in a world with enemies, filtered by the optional job `subject`; `input` is the number of matching hearthlings in this town. The handler can iterate visible enemies and call `COMBAT_FOCUS`. When several packages make suggestions, the higher priority is taken; ties keep the one registered first. Player-designated targets take priority. Suggestions can't bypass checks for defense zones, stance, threat and reachability.
- `skill_cast`: `subject` is the full skill name, `actor` is the caster, `input` is the main target ID; `args` are, in order, target type, whether automatic, cooldown steps, splash radius.
- `status_changed`: `subject` is the full status name, `actor` is the target. `input` is `STATUS_GAINED`, `STATUS_REFRESHED`, `STATUS_CLEARED` or `STATUS_EXPIRED`. `args` are, in order, target type, original applier, stacks, steps remaining. On removal, the stacks before removal are recorded.
- `combat_hit` notifies after health is deducted. `subject` is the related hearthling's job, `actor` is the one hit, `input` is the health actually lost. `args` are, in order, source ID, damage type, target type and remaining health. The target may have already left, so check the selection result again. Notifications are dispatched together on fixed steps; new combat events caused by handling a notification wait for later simulation steps.
- `attack_damage` handles damage from hearthlings to enemies; `damage` handles damage taken by hearthlings. Both are numeric patches, using `prefix` or `postfix`. `input` is the value before health is deducted, after armor and status multipliers have been applied. `actor` is the related hearthling. The first one's `args` are enemy ID, health before the hit, damage type, maximum health. The second one's are the hearthling's health before the hit, source ID, damage type, maximum health. Numeric patches don't provide world command services.
- Damage types are `HIT_MELEE`, `HIT_PROJECTILE`, `HIT_SKILL`, `HIT_PERIODIC` and `HIT_OTHER`. They cover melee, projectiles, new skills and custom ongoing effects between hearthlings and enemies. Wild animals, buildings, gizmo traps and some existing special damage use their own settlement paths.

Skills take effect directly on fixed steps; statuses, sources, skill cooldowns and focus-fire suggestions go into saves. Custom ranged main-hand weapons can specify models and firing frames; ballistics still follow the engine's flight and collision rules.

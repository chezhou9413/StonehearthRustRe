# Kingdoms and war beasts

Original Chinese document: [Kingdoms.md](Kingdoms.md)

API level 5. The top-level `kingdom_defs` in the manifest points to an array, for example `"file(data/kingdoms.json)"`. The following definitions use identifiers from the valley package.

```json
[
  {
    "id": "valley:kingdoms:brook",
    "base": "stonehearth:kingdoms:ascendancy",
    "name": "溪谷氏族",
    "description": "依溪而居的小部族，熟悉山地与林间小径。",
    "story": "的居民沿着溪水寻找新家。",
    "card": "/stonehearth/data/biome/images/temperate_400x300.png",
    "biome": "stonehearth:biome:temperate",
    "race": "goblin",
    "names": ["青叶", "涟漪", "小石"],
    "towns": ["青石渡", "苔溪"],
    "job_names": { "stonehearth:jobs:worker": "溪谷工" },
    "supplies": { "stonehearth:trapper:talisman": 1 }
  }
]
```

- `base` is one of the three built-in kingdoms and determines production, campaigns, default supply packs, and base jobs. Additional `supplies` are issued as physical items. Card assets, recommended biomes, supplies, and jobs must already be registered.
- Use `"loadouts": "file(loadouts/valley.json)"` to specify this kingdom's supply packs. The file's top-level `loadouts` lists options by pack identifier, and each pack's `content` specifies items (`uri` and `amount`) or gold (`"type": "gold"` and `amount`) by entry identifier. Standalone supply packs must list their own starting tokens and materials; gifts from the base kingdom are not issued again.
- `race` supports `human`, `goblin`, `orc`, `rabbit`, and full identifiers of registered expansion races. List multiple Hearthling types in the `residents` array. Starting Hearthlings and normal immigrants are drawn from it; if omitted, `race` is used.
- Use the `exclusive_jobs` array to list this package's expansion jobs that are only available to specific kingdoms. Multiple kingdoms in this package can list the same job. Unlisted jobs are determined by the existing job table. `job_names` only changes the display name.
- The maximum total number of kingdoms is 256, with the three built-in kingdoms first. Single-player, hosts, and clients display them in mod order; servers support `--kingdom valley:kingdoms:brook`. Combine with `--biome` to override recommended biomes. World callbacks use `read_string(":kingdom")` to read the full identifier of the town to which the current callback belongs.
- Use the `arrival.kingdom` of [commissions](Encounters-en.md) to restrict visits; `recruit` adds a new Hearthling after a successful delivery.

## Custom races

Write `"race_defs": "file(data/races.json)"` at the top level of the manifest. The file is an array of races; see [Reedwick race](examples/reedfolk/data/races.json) and [Kingdoms](examples/reedfolk/data/kingdoms.json).

- `id` uses `包名:races:短名`, and `name` supports translation keys. All expansion packages combined can register up to 251 races. Use full identifiers across packages and when setting out again.
- `bodies` is ordered by hairstyle index and takes 1 to 9 QB paths. The male hairstyle list can select at most the first 7. If only female appearances are provided, you can set `female_only: true`. Model paths start with the namespace, and `scale` is positive.
- `outfits` registers outfits by full job identifier. `stonehearth:jobs:worker` must be provided as the Worker outfit. If no outfit is specified for another job, Hearthlings wear that job's uniform, and equipped chest armor takes display priority. Each entry specifies `body` and can add `female` and `helmet`. Outfit matrices with the same name replace the corresponding body parts.
- The body retains the biped skeleton. Palms, fingers, feet, and toes can be rigged separately. Optional `leftEar` and `rightEar` move with the head; `tail` and `tailTip` move with the pelvis. The two tail segments extend along the positive Z axis of the QB.
- `attributes` takes three integer bonuses for Mind, Body, and Spirit. They are applied on first creation, and results are limited to 1 to 6.
- When `allowed_jobs` is empty, there are no additional restrictions; if filled in, it must include Worker. `exclusive_jobs` lists this package's race-specific jobs; kingdom and race restrictions both apply.

Furniture can specify the model's horizontal rotation in `components.mob.model_yaw_degrees`. This value is in degrees and is used for the orientation of templates, placement previews, and finished furniture; collision tiles and saved angles remain unchanged.

Wall-mounted fixtures require full support behind them by default. For fixtures attached to the wall only along their bottom edge (such as wooden wall lamps), set `"wall_mount_at_base": true` in `components.stonehearth:entity_forms` so templates and construction only check the bottom row of the back. The fixture still occupies its full collision space.

## API level 6 kingdom appearances

Model paths start with the namespace and point to QB files in the mod. The client reads models when generating appearance templates. As long as the assets are in the mod directory, players do not need to install the corresponding workshop package.

- `camp_models.banners` provides, in order, four models: the starting banner, vitality, strength, and ingenuity. Unavailable paths can use `null`. `camp_models.firepit` specifies the starting campfire.
- `goblin_models` applies to goblins that use the humanoid female skeleton. `body` points to the body model; `hair` and `tattoos` each provide at least one model. `outfits` specifies `body` and optional `female` and `helmet` by full job identifier. If there is no dedicated clothing, the entry from `stonehearth:jobs:worker` is used.
- Kingdoms that use hatching or commissions instead of daily recruitment can set `disable_daily_immigration` to `true`. Joining through the story and population limits still apply.

## Town campaigns

`progression` points to a JSON array of three groups of paths, for banners, hearths, and shrines respectively. Once enabled, this package's [story nodes](Encounters-en.md) deliver promotion invitations. Each path specifies `path`, `name`, `description`, and `icon`. They are displayed in menu order, and `path` retains the base kingdom's corresponding effect slots 0 to 2.

Hearths and shrines use `requirements` to specify conditions, supporting `happiness`, `give_item`, `stock_group`, `job_level`, and `net_worth`. Physical items are only counted; `give_item` must specify `keep_items` as `true`. `stock_group` uses `material`, `count`, and `label` to count a group of items by material.

Hearths can use `hearth` to specify upgrade entities. A shrine's `facility` provides normal and blessed entities with the same footprint; use `placed_item` to check the former. `shrine.attributes` gives bonuses for Mind, Body, and Spirit; `curiosity` is the curiosity multiplier; `job_start_level` is the starting level for the first job change, capped at the target job's maximum level.

## Skill summoning

Skills targeting enemies in [Combat skills](Combat-en.md) can include the following `summon` fields. Each trigger summons only one group of 1 to 12 creatures, for no more simulation steps than the skill's cooldown. Each war beast is drawn independently from the species list.

```json
{
  "summon": {
    "species": ["poyo", "fox"],
    "count": 3,
    "duration_ticks": 240,
    "interval_ticks": 24,
    "damage": 4,
    "speed": 3.5,
    "reach": 1.6
  }
}
```

Supported species are poyo, rabbit, squirrel, fox, raccoon, beetle, ant, doodles, and whelp. Use `model` to specify a mounted QB path and `scale` to specify a positive scale. Attack intervals are in simulation steps, speed is in tiles per second, and attack range is in tiles. War beasts chase the caster's target, and kills are credited to the caster. Changing jobs, losing the caster, or timing out dismisses them; pastures and hunters do not take control of war beasts.

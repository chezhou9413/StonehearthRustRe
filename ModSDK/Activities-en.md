# Facility operations, titles, and reputation

Original Chinese document: [Activities.md](Activities.md)

These definitions target API 7. Both clients and dedicated servers parse manifests, merge patches, and check references at load time. The authoritative side processes choices, work progress, remaining items, and titles in the world.

## Inviting festival messengers

Set `"manual": true` in a seasonal activity in the encounter catalog so the activity only accepts active invitations from this package. This field requires `season` to be specified and does not use the visitor's `arrival` condition. When calling `QUERY`, use `can_invite_festival` as the query name and the activity's full name as the parameter. If it returns 1, you can submit `FESTIVAL_INVITE` (367), passing the activity's full name, an empty string, and 0. The host rechecks the town level, crops, season, and learned designs. Activities that have already been invited or are still in progress cannot be started again. Other towns in the same world can decide independently whether to send an invitation.

## Installed facilities

Specify `"activity_defs": "file(data/activities.json)"` in the manifest. The root object only needs to contain the required tables. Facilities use the full names of registered installable items as keys, and activities share the same stage record. Each item can define only one main activity; rebuilding rules can be configured independently.

The following example assumes the package already contains a placeable training dummy. Footmen at level 2 or below can practice; if durability is below 20%, the dummy is repaired first.

```json
{
  "training": {
    "example:practice_post": {
      "jobs": {"stonehearth:jobs:footman": 2},
      "seconds": 4,
      "health": 1300,
      "disable": 20,
      "repair_job": "stonehearth:jobs:engineer"
    }
  }
}
```

| Table | Configuration and behavior |
| --- | --- |
| `training` | Work rewards are read from the job's `xp_rewards.training` and `repair`. Hearthlings can turn off training. Combat orders take priority |
| `research` | Changes into `expired` after `uses` uses. Each `modes` entry specifies a job, level, name, interval, experience, and an ordered `stages`. Stages determine the number of actions, model, cooldown, and discovery chance; `native` lists native crops by biome |
| `refits` | Each facility lists ordered operations. The worker takes one item from `inputs`, and after arriving and completing `actions`, the facility changes into `to`. It can return the original item, inherit material quality, produce additional items, or restore itself after a period of time. In-place replacement rechecks the footprint |
| `service` | `count` is the total number of servings. Drinks specify each serving's item through `cup`; food uses itself. Empty plates can leave a container according to `empty`, or request restocking with `replace`. Partially used serving plates can be moved but cannot be restored to full plates when stored |
| `piles` | `rate` specifies the quantity taken each time it is dismantled. Materials and total quantity come from the facility's resource node. Packaged items remain in the pile and retain their quality and IDs |
| `replace` | Rebuilding targets listed by full item name. Replenishment uses real town orders and is not triggered when the player deliberately demolishes something |
| `fishing` | `job` determines which job collects traps. Effective water volume is calculated from connected water, radius, and the number of overlapping traps. The product table `harvest` and live catch table `capture` are looked up by biome and season |
| `aquatic` | Associates stocked creatures, fish eggs, and growth stages with the same species. Each stage can set its own model, water depth, swimming speed, and duration |
| `gathering` | Generates foraging spots by biome, season, and density expressed in parts per million. `nodes` lists ground entities that can be gathered directly; `hive` specifies beehive lifetime, bee attacks, hibernation seasons, and bee protection equipment |
| `vines` | Sets spreading behavior by mature plant identifier. Cultivated plants use `planted` spreads, and wild plants use `wild`. After each spread, both the parent and child plants inherit the reduced count. Saves retain the remaining count and next growth time |

A spreading plant's `periods` is sorted from largest to smallest by remaining-count limit; each entry contains, in order, the count limit, base hours, and maximum additional random hours. `directions` weights are ordered as negative X, positive X, negative Z, positive Z, negative Y, positive Y. Ground cover plants use `walk` to specify the minimum steps, maximum steps, and maximum height difference per step; both vertical weights are zero. Wall-clinging or hanging species omit `walk` and specify models by season in `faces.side` or `faces.top`; at least `default` is required.

`FISH_TRAP_PLACE` (365) requires the caller to first obtain a shoreline tile by picking a point on the map. The parameter `a` is a JSON array containing a single point, for example `[{"cell":[12,7,16]}]`; `b` is the full item identifier of this package's fish trap, and `n` is the Trapper's ID. Select a Hearthling and read `fish_trap_count` and `fish_trap_limit` to display town usage. On submission, territory, shoreline, job, active status, and capacity are rechecked. Each callback accepts only one trap placement command.

## Shoreside facilities and fishing

Under the `fishing` of `activity_defs`, use the full URI of this package's furniture as the key. Existing dual-model fish traps use `bank_radius = 0`. For shoreside docks, fish ponds, or crab traps, enter 1 to 8 tiles; the player installs the furniture normally, and the host checks nearby shoreline where work is possible. When setting `rod = true`, specify at most one buoy model. Normal shoreside fishing does not specify a model, but harvesting and live catches can still be configured separately.

The entire mod shares one `angling`. At the top level of the `activity_defs` file, fill in three groups of `male / female / rabbit` animations; each group contains, in order, the JSON paths for casting, waiting, and reeling in. `phases_ms` specifies the milliseconds for the first and last stages respectively; their sum must be less than the simulated duration of one fishing action (`seconds × 9` milliseconds). For example, `seconds = 900` and `phases_ms = [2000,2000]` leave 4100 milliseconds of waiting in between.

- `job` takes a job alias, `radius` is the water query radius, and `volumes` is three water volume thresholds in ascending order. `harvest` looks up tables first by biome and then by season, and each level needs a `*` default entry. Each group specifies the draw ranges `rolls` and `entries`.
- Candidate entries specify `uri / weight / minimum / count`. The optional `levels` lists `[权重,经验]` for each level starting at job level 1; levels beyond the table use the last entry. `max_limit` is the limit for this item in the same town; 0 means unlimited.
- `lures` can specify up to 12 names or dictionary keys and can only be configured when using a fishing rod. Each candidate's `lure_weights` corresponds to these baits in order: 10 is the original weight, 0 disables it, and 100 means ten times. Facilities that use bait do not specify `capture`. Other facilities need to provide a live catch table.

## Titles and reputation

Specify `"title_defs": "file(data/titles.json)"` in the manifest. The Hearthling table `population` and equipment table `equipment` use "category/statistic name" as keys. Thresholds must be positive and strictly increasing, and durations are in game minutes. Names can be dictionary references; all languages share the same statistic name.

```json
{
  "population": {
    "totals/crafts": {
      "group": "工艺",
      "ranks": [
        {"required": 10, "name": "学徒", "description": "制作十件物品", "renown": 20},
        {"required": 50, "name": "巧匠", "description": "制作五十件物品", "renown": 80}
      ]
    }
  }
}
```

`totals/crafts` accumulates when finished products are created. Awarding experience, storing products, and collecting finished products do not count again. Each category only counts the highest level of reputation. Traits can specify multipliers in `renown_percent`; Hearthlings can keep a fixed title or automatically choose the newest title or the one with the highest reputation. Equipment follows the physical item when transferred, and combat records are calculated independently.

To record custom progress through the native API, first select a Hearthling in this town, then call `TITLE_CREDIT` (366). The parameter `a` is a registered Hearthling statistic name, `b` is empty, and `n` is a positive integer increment. Returns 1 when successfully queued. UI callbacks only display values; submission operations should be performed in the authoritative side's event or operation callbacks.

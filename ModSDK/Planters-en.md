# Planters and manual tending

Original Chinese document: [Planters.md](Planters.md)

On `stonehearth:farmer:all_crops`, use `mixintos` to merge `sh_core:planters`. Only native extensions that use seed selection commands or tending callbacks need to declare `native.min_api = 6`. Containers are looked up by full furniture identifier, and plants by stable keys in this catalog. When multiple packages extend the same catalog, use keys prefixed with the package name to avoid overwriting existing varieties.

## Definitions

| Scope | Fields | Meaning |
| --- | --- | --- |
| Catalog | `job`, `cooldown`, `decay_interval`, `decay` | Job identifiers that can craft the item, fixed tending interval, quality decay interval, and the non-positive change applied each time. Time uses game duration strings |
| Plants under `crops` | `name`, `category`, `level`, `item`, `plant`, `seed` | Display name, category, minimum level, normal harvest, optional whole plant, and seeds. If seeds are specified, the worker must actually collect one |
| Growth | `growth`, `regrow`, `bonus`, `extra`, `bonus_loot` | Duration of each stage, stage returned to after harvesting, optional accumulation interval after maturity, additional harvest drops, and accumulated drops. Stages start at 1, and the regrowth stage must precede maturity |
| Tending | `pollination`, `tend`, `quality_scale` | Whether pollination is possible, tending multiplier, and optional category proficiency. Multiplier definitions reuse the workshop's `component`, `field`, `maximum`, and `bonus_percent`; fields must be declared in automatic Hearthling components |
| Plant appearance | `scale`, `stages` | At least two stages. Each stage's `random` determines whether to choose one from `parts` or display them all. Each part specifies a QB virtual path `model` and three-dimensional `offset`, `scale`, and `glow`, and can set `rotation` |
| Furniture under `pots` | `choices`, `initial`, `clear`, `harvest`, `tending` | Available varieties, optional initial plant, whether clearing is allowed, and initial toggles for automatic harvesting and tending |
| Yield and position | `yield_count`, `capacity`, `scale`, `slots` | Main product quantity, accumulation limit, container multiplier, and three-dimensional `offset` and `rotation` for each planting point |

## Operations and queries

Submit `f.send(PLANTER_SELECT, "brightbell", "", i64::from(furniture_id))` in a callback with write permission. An empty string clears the pot. The C API uses `SH_PLANTER_SELECT`. Returning 1 means the command was queued; the actual plant change still waits for the worker to arrive. The host only accepts containers that are built in this town, belong to the calling package's namespace, and allow the selected variety. The same batch of commands can submit only one seed selection per piece of furniture.

Select furniture in this town through `f.select_entity(ENTITY_FURNITURE, furniture_id)`, then query with `FIELD`. The target selected for planting may differ from the plant actually in the pot.

| Query name | Return value |
| --- | --- |
| `planter` | 1 if the furniture supports potted plants |
| `planter_selected` | Pass a variety key as the second string parameter; 1 if it matches the target |
| `planter_stage` | 0 for an empty pot; other values start at 1 |
| `planter_quality` | Current plant tending value multiplied by 1000 |
| `planter_stored` | Number of items accumulated in the pot |

`planter_tended` is sent after a Hearthling completes one tending action. The subject is the plant key, `actor` is the Hearthling ID, `owner` is the owning player, and the location is the container coordinates. `input` is the quality value after tending; `args` contains, in order, the furniture ID, plant level, job tending amount, and Hearthling job level. Selecting seeds, beehive pollination, and viewing panels do not trigger it. Quality weights for the current harvest are calculated before the notification is sent; proficiency processed by the callback takes effect on the next tending action.

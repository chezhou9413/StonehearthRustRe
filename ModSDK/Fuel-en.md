# Station Fuel and Batch Completion

Original Chinese document: [Fuel.md](Fuel.md)

Declare `"fuel_defs": "file(fuels.json)"` at the top level of the manifest. Below is the [fuel table](examples/foundry/manifest.json) from the [Valley Foundry](examples/foundry/fuels.json).

```json
[
  {
    "station": "foundry:blacksmith:crucible",
    "capacity": 3,
    "per_use": 2,
    "fuels": [{ "item": "stonehearth:resources:coal:lump_of_coal", "units": 3 }]
  }
]
```

`station` points to furniture that can be deployed. Ordinary storage, stalls and chests can't be used for this. Each device is declared only once. You can replace `item` with a `material` material expression. Multiple rows can't match the same item, and food or the device itself can't be used. Counts, consumption and fuel values are integers from 1 to 65535, and filling up with any single fuel must be enough to start work once.

## Choosing fuel

If a workstation's `stonehearth:storage` declares `filter_list`, select the placed workstation to choose multiple fuels according to that table. Categories use the `stockpile` and `categories` structure of storage tables, and each workstation can display up to 63 categories. Only items matching both the category tags and `fuel_defs` can be delivered. New workstations select categories according to the category expressions in the `default_filter` array; if omitted, all are selected by default. Workstations that do not declare a filter table still automatically accept items in the fuel table.

Changing filters rechecks supplies in transit. The workstation keeps the remaining opened fuel and fuel reserved for the current batch, and moves other whole fuel items that it no longer accepts to an adjacent spot.

## Settlement

Haulers restock the device with physical items, which are removed from the shared supply once put in. A recipe's `ingredients` and a mod work's `inputs` are picked up separately. In the example above, steel ingots are made from iron ingots and charcoal, and the device separately burns coal lumps. Each coal lump provides 3 units, and each batch uses 2 units. The 1 unit left after the first batch stays in the device and no longer takes up a physical slot.

Normal orders, automatic assignment and manual mod work share stations. When a station is occupied exclusively, one batch's usage is reserved at the same time. Normal orders deduct it when output succeeds; step-based work deducts it on final success. If the batch is still on the bench after an interruption, the reservation stays with the batch. Cancelling, returning materials or failure releases it. Collecting finished items doesn't light the fuel again. When dismantled, unopened fuel can be returned, but converted remaining units can't turn back into items.

## Queries and events

Use [SELECT](Gameplay-en.md) to select this town's `station` or `furniture`, then read `FIELD`. Devices that don't declare fuel return `fuel_ready = 1` and `fuel_reserved = 0`; the other dedicated fields return `INVALID`.

| Field | Meaning |
| --- | --- |
| `fuel_capacity`, `fuel_slots` | Maximum physical slots and slots used |
| `fuel_units`, `fuel_reserved`, `fuel_available` | Total fuel value (including remaining units), reserved amount and unreserved amount |
| `fuel_per_use`, `fuel_ready` | Usage per batch, and whether the total fuel value is enough. Station occupancy and reachability are checked separately with `WORK_STATUS` |
| `fuel_value` | Pass the item catalog number in `n`; returns the fuel value per item, or 0 if it can't burn |

Subscribe to `craft_batch_completed` to count proficiency once for each successful production of a normal recipe. Use `subject` to filter by full recipe ID. The callback's `owner` is the town, `actor` is the crafter, `pos` is the work position, and `input` is the number of physical items produced in this batch. `args[0..4]` are, in order, the station ID (0 if none), fuel units actually used, order ID, and job level before this batch's experience was gained. The same order that maintains stock can produce several batches. Per-item handling still uses `craft_completed`, and mod-defined custom work uses its own completion callback. There's no need to deduct fuel again inside the callback.

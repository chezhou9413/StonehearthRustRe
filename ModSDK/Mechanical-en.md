# Mechanical Power and Automatic Production

Original Chinese document: [Mechanical.md](Mechanical.md)

Add `"mechanical_defs": "file(data/mechanical.json)"` at the top level of the manifest. Pure data packages can run. Native handlers need to declare a `native.min_api` that supports the mechanical API; the [Rust constants](sh_mod_api/src/lib.rs) and [C header](include/sh_mod.h) are available.

## A water-wheel processing line

The four pieces of furniture and two items in the example below need to be registered separately in this package. Following the example direction, place the water wheel, input box, mill and output box along the X axis, with neighboring anchor points one cell apart. If the actual models are larger, change the port offsets on the neighboring sides to the real anchor distances as well.

```json
[
  {
    "item": "milling:wheel",
    "ports": [[1, 0, 0]],
    "output": 8,
    "water": { "cell": [0, -1, 1], "minimum": 8, "downstream": [0, -1, 2] }
  },
  {
    "item": "milling:grain_bin",
    "ports": [[-1, 0, 0], [1, 0, 0]],
    "storage": "input"
  },
  {
    "item": "milling:mill",
    "ports": [[-1, 0, 0], [1, 0, 0]],
    "process": {
      "power": 5, "priority": 10, "ticks": 120,
      "inputs": [{ "item": "milling:grain", "count": 2 }],
      "product": { "item": "milling:flour", "count": 1 },
      "maintain": 20
    }
  },
  {
    "item": "milling:flour_bin",
    "ports": [[-1, 0, 0]],
    "storage": "output"
  }
]
```

- `item` can be an item URI or short key. Each piece of furniture can only be registered once, and can't be shared with fuel stores, chests or stalls. Filling in only `item` and `ports` defines a transmission shaft.
- Ports and water intake points are relative to the furniture anchor point and rotate with the placement direction. Only devices in the same town that are installed, turned on and whose ports point at each other are connected. Turning off a relay device disconnects the line. Moving and removal are checked each round, and connections are only rebuilt in towns whose layout changed.
- `output` is the rated power value. If `water` isn't specified, output is constant. The water amount in the water wheel's intake cell must reach `minimum` (1–16). If a downstream cell is specified, the downstream water must also be lower; if sampling goes out of bounds, it stops. This model judges by water level difference and doesn't measure instant flow speed.
- `storage` can be `input`, `output` or `shared`. Containers must have a public `stonehearth:storage`. Use `input_crate` and `output_crate` to have haulers restock and carry away finished goods; input boxes should have matching filters set. Shared boxes can both supply materials and receive goods; the same physical item still stays in its original box. Each box receives goods according to its current filters.
- Each recipe supports several ingredients and one kind of finished product. `ticks` is the positive integer number of simulation steps at full power; allocation happens every 5 steps, and completion time is rounded up to a whole round. `priority` defaults to 0; higher values go first, and equal values are ordered by device ID ascending. `maintain` can be omitted; if filled in, it judges by physical items that can be picked up in the whole town plus the same kind of output already scheduled this round, and the last batch is allowed to exceed the target.

## Recipe switching and variable power

API 3 devices can replace a single `process` with a non-empty `processes` array. Both can't be provided at the same time. The first entry is used by default, and indexes start from 0. Switching clears the unfinished work time of this batch, and keeps the accumulated batch count, on/off state and finished physical items. Choosing the current recipe again keeps progress.

```json
{
  "item": "milling:mill",
  "ports": [[-1, 0, 0], [1, 0, 0]],
  "processes": [
    {
      "power": 8, "min_power": 2, "ticks": 120,
      "inputs": [{ "item": "stonehearth:food:wheat:wheat_bale", "count": 5 }],
      "product": { "item": "stonehearth:food:flour", "count": 2 }
    },
    {
      "power": 8, "min_power": 2, "ticks": 150,
      "inputs": [{ "item": "stonehearth:food:corn:corn_basket", "count": 5 }],
      "product": { "item": "stonehearth:food:corn_meal", "count": 3 }
    }
  ]
}
```

`min_power` lets a device run slower when power is short; the range is 1 to `power`, and it defaults to `power`. Each round, work time is scaled by allocated power divided by rated power. In the example, getting 4 power means half speed, and less than 2 means it stops. Work time less than a whole step is saved with the device.

On the simulation side, after selecting this town's `furniture`, call `send(MACHINE_RECIPE, "", "", 1)` to switch to the second recipe; accepted returns 1. Invalid devices or out-of-range indexes return `INVALID`. Clients use `UI_ACTION` to send requests, and the authoritative side rechecks device ownership and type in the handler.

## Water level and falling-water drive

API 3 supports replacing a water wheel's whole `water` section with `wheel`. In the example below, when the three bottom cells are full of water, it provides 40% of rated power. There is a column of falling-water sampling points on each of the left and right sides.

```json
{
  "item": "milling:wheel",
  "ports": [[1, 0, 0]],
  "output": 20,
  "wheel": {
    "bottom": [[-1, -1, 1], [0, -1, 1], [1, -1, 1]],
    "bottom_percent": 40,
    "left": [[-1, 1, 1]],
    "right": [[1, 1, 1]],
    "flow_at_full": 64
  }
}
```

- None of the three groups of sampling points can be empty, and coordinates rotate with the device. `bottom` averages each cell's actual water amount as a proportion of a full cell, then multiplies by `bottom_percent` (0–100). Out-of-bounds sampled cells count as having no water.
- `left` and `right` count the actual water that passes the sampling height this round and falls downward across at least two cells. The same column can't be repeated within or across the two groups. The sampling height includes the source cell, not the landing cell. Left minus right gives the net falling water; when the absolute value reaches `flow_at_full`, falling water alone provides rated power. Each full cell of water is 16.
- Bottom and side contributions are each rounded down and then added, and the maximum doesn't exceed `output`. Devices only observe the fluid; water is settled by the hydrology system.

## Automatic settlement

Each round, the host or dedicated server first deducts items reserved by hearthlings and cargo slots in transit, then reserves this round's power, ingredients and space by priority. Devices only use containers on the same network, and don't touch ingredients if the target capacity is short. Pausing, losing power, missing stock or a full warehouse keep progress. The next round recalculates based on current reservations; hearthlings can take items between two rounds. Only when this batch is complete are materials deducted, normal-quality physical items generated, and the workshop and hauling systems notified, all together. Unattended operation doesn't give hearthlings experience.

Device on/off state, progress and completion count are saved and synced with the furniture. Restoring requires a consistent device catalog. The network ID is the smallest furniture ID in the current connected group; it changes after a split, so it can't be used as a long-term identifier.

## Queries and operations

First select installed `furniture` in this town, then query with `FIELD`. Panels show the result of the most recent simulation settlement.

| Field | Meaning |
| --- | --- |
| `mechanical`, `machine_enabled` | Whether it's a mechanical device, and whether it's turned on |
| `power_network`, `power_generated` | Current network ID, and power produced by this machine |
| `power_supply`, `power_demand`, `power_used` | Total supply, rated demand and allocated power on the same network |
| `power_rated`, `wheel_flow` | Rated output, and net falling water in the last round; left is positive |
| `machine_recipes`, `machine_recipe` | Total number of recipes and current recipe index. When a single `process` is used, the index is 0 |
| `machine_recipe_product`, `machine_recipe_yield`, `machine_recipe_ticks`, `machine_recipe_power` | View the product catalog index, yield, rated work time and rated consumption for the recipe index given in `n` |
| `machine_power`, `machine_min_power`, `power_received` | Rated consumption, minimum consumption and actually received power of the current recipe |
| `machine_ticks`, `machine_maintain` | Rated work time and stock target of the current recipe; returns 0 if no target is set |
| `machine_progress`, `machine_completed` | Work steps done so far, and total completed batches |
| `machine_product`, `machine_yield` | Product catalog index, and yield per batch |
| `machine_inputs`, `machine_input`, `machine_input_amount` | Number of ingredient types, and the item index and quantity of a given ingredient. The last two put the recipe row number starting from 0 in `n` |
| `network_stock`, `network_room`, `shared_stock` | Put the item URI in `b`; returns available ingredients across the network, matching available output slots, and the number of items that can be moved in from other shared boxes |
| `machine_status` | Idle, off, producing, no power, no ingredients, full, target reached and station busy correspond to `MACHINE_IDLE`, `MACHINE_OFF`, `MACHINE_RUNNING`, `MACHINE_NO_POWER`, `MACHINE_NO_INPUT`, `MACHINE_NO_SPACE`, `MACHINE_SATISFIED` and `MACHINE_BUSY` |

In an operation callback on the simulation side, after selecting the device, call `send(MACHINE_ENABLE, "", "", 0)` to turn it off; pass 1 as the last parameter to turn it back on. Invalid devices or parameters return `INVALID`. Clients send requests through `UI_ACTION`, and the handler must recheck which device types this package is allowed to operate.

To transfer directly within the same network, first select the target input box or shared box. Use `send(FIELD, "shared_stock", "milling:grain", 0)` to see the grain available in other shared boxes. On the simulation side, call `send(MACHINE_PULL, "milling:grain", "", 2)` to move two whole physical items into the target box, keeping quality and shelf life. If the target has no space, the network is disconnected, the first network split hasn't finished, or the amount can't be gathered, it returns 0; accepted returns 1. Each callback submits only one transfer, and it can't be submitted in the same batch as `TAKE`, `CHANGE_GOLD` or delivery settlement. Previews only read the most recent network state; connections and inventory are checked again on submit.

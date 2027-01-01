# Farms and Water Engineering

Original Chinese document: [Water.md](Water.md)

Specify `"water_defs": "file(data/water.json)"` at the top level of the manifest; data packages can define irrigation on their own. DLLs that control pumps, gates or custom growth conditions use `native.min_api = 2`. Replace the item and crop names in the example below with registered furniture and crops.

```json
{
  "devices": {
    "canals:pump": { "type": "pump", "intake": [0,-1,-1], "outlet": [0,2,1], "flow": 3 },
    "canals:sluice": { "type": "gate", "cell": [0,-1,0] }
  },
  "crops": {
    "canals:rice": { "radius": 3, "minimum": 48, "dry": 600, "irrigated": 1200, "flooded": 850 }
  }
}
```

## Extendable water pipes and sluice gates

The `pipes` table of `water_defs` uses pumps registered by this package as keys. The following fragment is at the same level as `devices` above. Water is measured in units of 1/16 tile. A pump's `flow` controls intake speed, and `discharge` controls discharge speed. When discharge is blocked, only the amount the reservoir can hold is taken. Removing a pump releases stored water into nearby tiles that can hold water.

```json
{
  "pipes": {
    "canals:pump": {
      "max_length": 6, "capacity": 160, "discharge": 12,
      "vertical": "/canals/models/vertical.qb",
      "horizontal": "/canals/models/horizontal.qb"
    }
  }
}
```

`max_length` is 1 to 32, `capacity` is 1 to 1024, and `discharge` is 1 to 16. The pipe segment model's origin is at the center of its bottom face. After selecting a facility, use `FIELD` to read `pipe_limit`, `pipe_length`, `pipe_direction`, `water_stored`, and `water_capacity`. The outlet is one tile beyond the last segment. When all pipe segments are retracted, the device's default outlet is used.

Sluice gates can add `"size": [4, 4]`. Starting from `cell`, the gate extends in the positive local X and Y directions, 1 to 16 tiles in each direction. If no size is specified, it is treated as a single tile.

## Regrowing from the remaining plant

If `components.stonehearth:crop` is given in `sh_core:renewal` of the crop entity, the farmer picks the ripe product and the plant stays in its cell. If not set, the crop is harvested and replanted as normal. Extra products reuse the entity's `stonehearth:loot_drops`.

```json
{
  "components": {
    "stonehearth:crop": {
      "sh_core:renewal": {
        "renewal_time": "4d+18h",
        "seasons": {
          "summer": { "renewal_time_multiplier": 2 },
          "winter": { "disable_renewal": true, "destroy_resource": true }
        }
      }
    }
  }
}
```

In the example above, for each regrowth cycle the host draws 4 days plus 0 to 18 hours for each plant; summer doubles the duration. Timer results are saved with the world. When switching between consecutive fruiting seasons, time is adjusted according to the unfinished proportion, and irrigation likewise only affects the remaining time. `disable_renewal` makes the plant dormant in that season, starting a new cycle in the next fruiting season. `destroy_resource` controls whether unpicked fruit falls when seasons change. Changing crops or leaving land fallow removes perennial plants that have not fruited; the final ripe crop can still be harvested.

## Surface farming layouts

Merging the `field_types` of `stonehearth:farmer:all_crops` can define multiple field types. The following example retains normal farmland and moves oak trees to a separate forestry area.

```json
{
  "field_types": {
    "farm": {
      "name": "农田",
      "size": { "min": 1, "max": 11, "valid_x": [1, 3, 5, 7, 9, 11] },
      "pattern": [[2], [1]],
      "allow_disable_harvest": true
    },
    "grove": {
      "name": "林场",
      "size": { "min": 5, "max": 11, "valid_x": [5, 8, 11], "valid_y": [5, 8, 11] },
      "border": 1,
      "pattern": [[1, 1, 1], [1, 2, 1], [1, 1, 1]]
    }
  },
  "crops": { "oak_tree": { "field_types": { "grove": true } } }
}
```

Layouts are sorted by stable keys, with `farm` first. Crops without a declared use go into `farm`. A crop's `field_types` can list multiple allowed field types. Side lengths range from 1 to 255; if `valid_x` and `valid_y` are omitted, the entire range is allowed. If specified, they must be increasing and both endpoints are inclusive. Drawing a selection snaps down to an available side length. After rotation, the constraints on the two axes swap with the pattern.

`border` is the number of empty tiles left on all four sides. Inside, `pattern[x][z]` is tiled repeatedly: 0 leaves the tile empty, 1 only tills it, and 2 tills and sows it. The minimum size must contain at least one planting spot. Empty areas still belong to the field and are restored from saves. `allow_disable_harvest` allows players to toggle automatic harvesting and works both on the surface and underground. When `default_disable_harvest` is true, surface layouts retain mature crops by default, and the previous crop is fully harvested after changing crops or leaving the field fallow.

After selecting `farm`, use `read_string(":layout")` to read the definition key: normal farmland is `farm`, and underground farmland is `underfarm`. The numeric fields `harvest_enabled` and `can_toggle_harvest` indicate whether harvesting is automatic and whether the player can toggle it respectively.

## Underground farms

If a mod merges into `stonehearth:farmer:all_crops`, farms in mines become available. Surface and underground share the field-marking tool; preview, clicking, sowing, inventory placeholders and server validation use the actual floor. The example below allows turnips to be grown on underground dirt and rock, up to 8×8 cells.

```json
{
  "field_types": {
    "underfarm": {
      "terrain": { "dirt": true, "rock": true },
      "size": { "max": 8 }
    }
  },
  "crops": {
    "turnip": { "field_types": { "underfarm": true } }
  }
}
```

Underground farms need a flat, walkable and unoccupied area on the same level, and can't cross the boundary between the surface and caves. Every underground cell can be planted. Seed and farmer level limits are the same as on the surface. If `underfarm` isn't provided, fields can only be marked on the surface.

## Irrigation and environment

Each device or crop may have only one definition. Farms add up the water in the area from the crop's level and the soil layer below; a full cell is 16. Radius 0 means inside the field; radius 1 to 8 means the number of cells extended outward along the four sides and corners. If the crop layer inside the field has water, `flooded` is used first; otherwise, if `minimum` is reached, `irrigated` is used; if not enough, `dry` is used. Multipliers are per-mille values from 1 to 10000, where 1000 is normal speed. Replanting doesn't affect the crop rules used by old plants. Adjustments only change the remaining time of the current stage and later growth stages; spoilage time after ripening isn't affected.

Use `QUERY town_farms` to get the number of farms in this town, then enumerate with `SELECT_NTH "farm"` or select by zone ID with `SELECT "farm"`. Read `FIELD`'s `id`, `owner`, `x`, `y`, `z`, `width`, `depth`, `flooded` (number of flooded cells), `modifier` (this package's multiplier) and `growth` (combined irrigation and mod multiplier for the chosen crop). `read_string(":name")` and `read_string(":crop")` read the field name and chosen crop URI respectively.

## Fertilizing

At the top level of `stonehearth:farmer:all_crops`, use `sh_core:fertilizers` to map item URIs to that item's `entity_data` field name. Field layouts can set `allow_fertilizing: false` to prohibit fertilizing. Only Farmers with the `farmer_fertilizer` perk collect whole bags; each growing crop consumes one dose, and experience is read from `base_exp_per_fertilize`.

| Field | Meaning |
| --- | --- |
| `components.stonehearth:stacks.max_stacks` | Number of usable doses per bag, a positive integer |
| `ilevel` | Fertility compared when choosing between high-efficiency and normal fertilizer |
| `quality_chances` | Array of pairs consisting of product quality and probability, with quality from 2 to 4. Values are first adjusted by item quality, then accumulated from highest to lowest |
| `megacrop_multiplier` | Giant crop probability multiplier, default 1. The original crop's level requirement must still be met, and the same plant retains the random value from sowing |
| `dirt_model.models` | Soil overlay model after fertilizing, configurable by layout key. An empty path means nothing is drawn |

Fertilizer preferences are set by the field's owner. Farmers first use matching opened fertilizer, then collect whole bags from the ground or containers. Bags are only opened when fertilizer is actually applied; the remainder is saved with the Farmer. Canceling midway releases reservations on the plot and the supply. When `farm` is selected, `fertilized` returns the number of plants in that field still affected by fertilizer.

## Pollination and mature appearance

Register devices with `sh_core:pollinators` at the top level of `stonehearth:farmer:all_crops`, using installable item URIs as keys. When a recipe's main product matches the device's `stonehearth:renewable_resource_node.resource`, the finished product inherits the device's quality, and the node's `resource_loot_table` is drawn separately.

```json
{
  "sh_core:pollinators": {
    "orchard:hive": {
      "period": "6h+90m", "range": 36, "targets": 4,
      "gain": 1, "loss": 15, "thresholds": [80, 210, 460], "max_score": 600,
      "chances": [0.04, 0.08, 0.14, 0.21], "active": [true, true, true, false],
      "plant_buff": "orchard:buffs:pollinated", "planter_max_gain": 4
    }
  }
}
```

`active` is ordered by spring, summer, autumn, and winter. Each cycle selects 1 to `targets` targets within the range of the three coordinate axes. Each crop in this town receives one pollination and gets `gain` points, plus one additional point if crop quality increases according to the `chances` corresponding to the device's quality. Obstructions or no targets deduct `loss` points. Select `furniture` to query `pollination_range`, `pollination_active`, `pollination_score`, and the number of available targets before the previous outdoor pollination cycle, `pollination_targets`. When a recipe waiting stage's `seasons.winter.disable_renewal` is true, it pauses in winter and continues from the remaining progress the following year.

`plant_buff` can reference a status with a positive duration `duration`. When enabled, wild or town-owned surface plants of category `plants` that do not have the `no_pollination` material tag can be pollinated, and can be pollinated again after the status ends. Plant quality is retained through harvesting and transplanting. When `planter_max_gain` is greater than zero, planted herb pots in this town that are not on a tending cooldown share the same cycle's capacity. The amount of tending uses the pollination device's quality. When a single yield is 1, points are calculated according to `gain`; otherwise, half the yield rounded up is used, up to `planter_max_gain` points.

An individual crop entry in `crops` can set `pollinatable: false` to prohibit pollination, and use the `mature_models` array to add equally probable mature model paths. Use `"sh_core:giant": {"level":6,"chance":0.001,"scale":2,"count":0,"products":{"orchard:giant_apple":1}}` to set the sower's level, giant crop probability, scale, normal yield, and special products. `count` is the number of additional full baskets; `harvest_basket: true` additionally calculates the carried harvest according to the normal crop's `stacks_per_harvest` and applies the Farmer's increased-yield perks. Combining the same crop into one basket retains the highest quality. Giant crops must have at least one product. After selecting `crop`, you can read `pollinatable`, `mature_variants`, `giant_level`, and `giant_chance_ppm`, which is measured in millionths.

After irrigation crops are declared or `farm_water_changed` is subscribed to, the host updates farm water at the end of the hydrology step. Read it with `send(FIELD, "water", "", 半径)`. When the water amount at any radius or the number of flooded cells changes, each field is notified at most once per hydrology step; `owner` is the town, `actor` is the zone ID, `pos` is the starting point, `input` is the total water at radius 8, and `args[0]` is the number of flooded cells. A dry field with no change on the first round isn't notified. You can combine this with existing season and weather events to apply adjustments.

## Devices and calls

Offsets are relative to the furniture anchor point, rotate with facing, and are -16 to 16 on each axis. A pump's two openings must be different, and flow is 1 to 16 per processing. Devices default to pump off or gate open. Closing a gate blocks water flow in its cell, and the water stays in the original cell. Flow resumes after opening the gate or removing it. Device state is synced and saved with the installed furniture.

| Call | a | b | n | Result |
| --- | --- | --- | --- | --- |
| `WATER_VOLUME` | Center coordinate text, e.g. `20,8,40` | Empty | 0 to 8 | Instant physical water amount in a square area at the same height, including water stored inside gates. UI can query it too |
| `WATER_DEVICE` | Decimal text of the furniture ID | Empty | 0 stop pump or open gate, 1 forward or close gate, -1 pump in reverse | Only the package that declares the device can operate installed devices in this town that aren't being demolished or moved |
| `WATER_PIPE` (362) | Decimal text of the furniture ID | Direction text: 0, 1, 2, 3, 4 mean up, forward, left, back, and right respectively | Number of pipe segments | Only pumps from this package; pipes and outlets cannot exceed boundaries or be blocked. Set both direction and length to 0 to retract |
| `FARM_MODIFIER` | Decimal text of the farm ID | Empty | 1 to 10000 | Sets this package's per-mille multiplier for this field in this town; 1000 removes it. Packages are multiplied one by one in namespace order, limited to 0.001 to 10 times per step |

Writes are limited to simulation callbacks; returning 1 means accepted, 0 means conditions not met, and parameter errors return `INVALID`. Use `UI_ACTION` to request server operations. After selecting `furniture`, read `water_device` (0 normal, 1 pump, 2 gate), `water_mode` and `water_moved` (signed actual water amount of the last pump). After turning on, devices are processed in turn by device ID starting from the next hydrology step, at most 128 pumps per step. Not enough intake water, a saturated or blocked outlet limits the flow; if nothing can be transferred, no water is deducted.

```rust
//在声明设备的模组 action 回调中，subject 是家具编号。
let Some(id) = (unsafe { call.subject.read() }) else { return ERROR };
let accepted = unsafe { call.send(WATER_DEVICE, id, "", 1) };
```

# Animal Habitats and Pastures

Original Chinese document: [Animals.md](Animals.md)

Declare `"animal_defs": "file(data/animals.json)"` at the top level of the manifest. Each rule specifies a full species URI and a non-empty array of biome URIs, matched against the actual biome. Custom biomes that reuse the temperate climate need to be listed separately. The example below can directly adjust two base-game species.

```json
[
  {
    "species": "stonehearth:deer",
    "biomes": ["stonehearth:biome:temperate"],
    "spawn_per_mille": 1500
  },
  {
    "species": "stonehearth:sheep",
    "biomes": ["stonehearth:biome:desert"],
    "pasture": true,
    "breeding_per_mille": 750,
    "yield_per_mille": 500
  }
]
```

The same species in the same biome can only be configured once. All three multipliers accept integers from 0 to 10000, default 1000. After spawning and harvesting are settled in whole units, the remainder decides whether one extra unit is settled. For example, 1500 guarantees one unit, with a half chance of getting one more.

| Field | What it affects |
| --- | --- |
| `spawn_per_mille` | Adjusts the spawn count of the chosen species when a den is first discovered. A den scene for that species must already exist. Doesn't change trapping, shop pets, story spawns or shepherds going out to bring in new stock |
| `pasture` | Whether this livestock species can be chosen. The pasture interface and host commands both check it. Sheep, poyo birds and rabbits are allowed by default; extension livestock are off by default |
| `breeding_per_mille` | Speed of a new breeding round; the species' minimum breeding interval still applies. 0 pauses breeding |
| `yield_per_mille` | Number of units from pasture slaughter, shearing, egg laying and periodic products of extension livestock. 0 still uses up this round's production or slaughter opportunity |
| `product` | Replaces the slaughter product table with a registered item. Required for extension livestock that are allowed to be kept |
| `renewable` | Only for extension livestock that can be kept. After growing up, it automatically produces `hours` every `item` game hours; the interval is an integer from 1 to 65535. Malnutrition interrupts production, and being cared for speeds it up |

Purely wild species only support the den multiplier. Supported base-game aliases all start with `stonehearth:`, including `deer`, `deer_horned`, `red_fox_wolf`, `racoon`, `squirrel`, `bitsy_ant`, `beetle`, `doodles`, `monsters:avian:duckduck` and `monsters:avian:ostrich`.

## Registering livestock

1. In the mod's merged definitions, add an entry keyed by the adult entity URI to `stonehearth/jobs/shepherd/shepherd_pasture/shepherd_pasture.json` in `components/stonehearth:shepherd_pasture/pasture_data`. Following the existing livestock, set `name`, `min_population`, `max_num_per_10_square_unit`, `base_reproduction_period`, `min_reproduction_period`, `feed_uri` and the optional `reproduction_uri`. Feed needs both an item and a matching `:ground` entity defined.
2. Register the adult entity's model, attributes, calories, social behavior and animation table, and provide eating and cute-pose animations. If there are eggs or young, connect them in order to the adult through `stonehearth:evolve_data`, `current_stage` and `evolve_time` of `next_stage`. Extension livestock use the shepherd's bringing in stock, leading back, feeding, breeding, getting lost and slaughter. Extension livestock in dens appear as tameable adults and have no separate hunting loot table.
3. Add a rule to `animal_defs`. The mod must register all the URIs below itself.

```json
[
  {
    "species": "ranch:goat",
    "biomes": ["ranch:highland"],
    "pasture": true,
    "product": "ranch:meat",
    "renewable": { "item": "ranch:milk", "hours": 24 }
  }
]
```

Each livestock species in `pasture_data` can use `level_requirement` to specify the Herder level required to introduce it. Omitting it or setting it to 0 means there is no level requirement. If specified, the highest level among active Herders in this town is used; borrowed Hearthlings and those on expeditions do not count. Level changes do not affect existing herds. The optional `max_population` limits the total number of animals in a single pasture and must be greater than or equal to `min_population`. Capacity is calculated as area multiplied by density per hundred tiles, rounded, and then clamped between these two values.

Expansion livestock can also set `"sh_core:animal_products": {}` under the species entry in `pasture_data`, while retaining `"pasture": true` in the habitat rules and omitting the fixed `product` and `renewable`. Slaughter and periodic products read the adult animal entity's `stonehearth:resource_node` and `stonehearth:renewable_resource_node` components respectively; each produces `resource` and draws `resource_loot_table`. Cycles support random intervals in the form of `"renewal_time": "22h+6h"`, as well as `seasons.<季节>.renewal_time_multiplier`. Each adult animal draws its interval independently, and remaining progress is converted when seasons change.

If the periodic product is itself an automatic harvesting node, set `"sh_core:animal_products": { "collect_node": true }`. The target entity's `stonehearth:resource_node` must declare `auto_harvest: true` and provide a drop table. The simulation processes this table directly, and the node itself is not generated as an item.

There can be at most 99 livestock species; the first three are sheep, poyo birds and rabbits, and the rest are sorted by URI. Saves validate livestock order and habitat rules; multiplayer validation uses the merged definitions.

## Herder care and odors

The `care_buff` and `stench_buff` of `sh_core:herding` point to definitions for care and slaughter odors respectively. Use `improved_buffs` in the same file to specify another pair of URIs; after a Herder gains the perk of the same name, direct care and slaughter use that pair. Animals eating feed on their own still use normal care, which does not override enhanced care already in effect.

```json
{
  "improved_buffs": {
    "care_buff": "ranch:buffs:care_major",
    "stench_buff": "ranch:buffs:stench_minor"
  }
}
```

The `duration` of both effects uses a fixed positive duration with units. Care reads `modifiers.reproduction_rate_multiplier.multiply` and `modifiers.renewable_resource_rate_multiplier.multiply`, which scale breeding time and product regeneration time respectively. Odors read `modifiers.compassion.multiply`; while active, Hearthlings cannot leave town to search for animals, and repeated slaughtering accumulates the duration of odors of the same tier.

If care uses `stonehearth:buff_scripts:periodic_health_modification`, provide a positive integer `health_change` and a cycle `pulse` in `script_info`; use `pulse_immediately` and `pulse_on_destroy` to control the initial and final healing. Percentage-based healing is not supported. Refreshing the same care does not retrigger the initial healing; the remaining duration and the timer for the next healing are saved with the animal.

## DLL API

- `QUERY "species"` gets the number of livestock species. Use `SELECT_NTH "species"` to enumerate from 0, or `send(SELECT, "species", "ranch:goat", 0)` to select by URI. Numeric fields include `index`, `pasture`, `spawn`, `breeding`, `yield`, `minimum`, and `renewal_hours`. Use `read_string(":uri")` and similar queries to read `uri`, `name`, `feed`, `product`, and `renewable`. Here, `product` is the main slaughter product, either explicitly specified or read from the adult animal entity.
- `renewal_min_minutes` and `renewal_max_minutes` return the production cycle range for the current season; both endpoints are the same for fixed cycles. When `collect_node` is 1, `renewable` indicates the first possible item in the automatic harvesting drop table.
- After selecting `species`, `min_level` is the required Herder level, `maximum` is the optional animal capacity, and `can_introduce` is 1 when biome, feed definition, and level requirements are met. `SET_PASTURE` uses the same checks as the built-in interface.
- `QUERY "town_pastures"` gets the number of pastures in this town. Enumerate with `SELECT_NTH "pasture"` or select by zone ID with `SELECT "pasture"`. Numeric fields are `id`, `owner`, `x`, `y`, `z`, `max`, `feed` (units remaining), `count`, `hungry` and `young`. Text fields are `species` and `name`.
- `cared_for` returns the total number of livestock in that pen still receiving care; `improved_care` only counts those receiving enhanced care.
- `send(QUERY, "pasture_allowed", "ranch:goat", 0)` checks biome eligibility and feed. In a simulation callback, `send(SET_PASTURE, "ranch:goat", "", zone_id)` assigns a livestock species to a pasture in this town that has no species chosen. Returning 1 means accepted, 0 means rejected. Each pasture can be assigned at most once in the same batch of callbacks, and this command can't release an existing herd back to the wild.

# Merchants, Stalls and Delivery Requests

Original Chinese document: [Encounters.md](Encounters.md)

Declare `"encounter_defs": "file(data/encounters.json)"` at the top level of the manifest. The example below uses the `fair` namespace. Merchant goods lists and requests are resolved by item URI or short key, and text supports dictionary references. Definition identifiers must be this package's namespace plus a local name, and the local name is at most 128 UTF-8 bytes.

```json
{
  "merchants": [
    {
      "id": "fair:smith", "name": "铁器商", "title": "铁器商来访",
      "gold": 250, "min_tier": 1,
      "offers": [{ "item": "stonehearth:refined:iron_ingot", "count": [2, 6], "price_percent": 110 }],
      "buys": ["stonehearth:resources:iron:ore"]
    }
  ],
  "quests": [
    {
      "id": "fair:shipment", "title": "供应铁锭", "description": "向商队交付两块铁锭。",
      "speaker": "铁器商", "deadline_hours": 48, "min_tier": 1,
      "requires": [{ "item": "stonehearth:refined:iron_ingot", "count": 2 }],
      "gold": 50, "repeatable": false
    }
  ]
}
```

## Merchant rules

- A merchant item's `count` can be a positive integer or an inclusive range. The lower bound may be 0, and the upper bound must be positive. The host draws a value each time visiting inventory is generated; if 0 is drawn, that item is not sold during this visit.

- `offers` and `exclusive_offers` must contain at least one entry combined, and each type of item is listed only once. Items in `offers` must be available for purchase in shops. `price_percent` defaults to 100 and applies to the existing purchase price calculation. Inventory, quality, funds, and merchant buying prices retain town bonuses. If `buys` is omitted, normal buying rules apply; an empty array means nothing is bought; if a list of items is provided, only sellable items in that list are bought.
- A licensed goods list `exclusive_offers` must be bound to a stall from this package. Each group looks like `{"items":["fair:silk","fair:spices"],"count":[2,4],"max_unique":1,"price_percent":120,"fine_percent":20}`. On each visit, the specified number of distinct item types is drawn, then a quantity is drawn for each type. For items that support quality, one additional Excellent item is added according to the group's percentage; if the probability is omitted, shop rules apply. Items from this package with a positive price can be sold exclusively at this package's licensed stalls. Items from other packages must still be publicly purchasable and have a positive price. The selection pools for normal shops and travel gifts remain unchanged.
- Adding `"stall": "fair:trade_stall"` binds a registered furniture type. A visit requires a matching stall in this town that is built, unoccupied, past its cooldown, and not being demolished, moved or packed up. The eligible stall with the smallest ID is chosen automatically. The same merchant in the same town can only keep one session. If the bound stall becomes invalid, the visit ends; goods that have already been paid for use the original delivery-on-departure process.
- `min_tier` is the minimum tier of this town. Merchants can't be invited during the Titan storm. After a merchant visits, the existing trade interface is used, and the authoritative side settles based on the actual remaining stock, sellable inventory and both sides' funds.

## Daytime markets and lodging

The `markets` arrays across all enabled packages can register at most one market. The town schedules the day's visitors at the starting hour in `hours`, and visitors leave in batches after the ending hour. `visit_gap` and `depart_gap` are inclusive ranges of game-minute intervals for arrivals and departures respectively. `bad_weather` accepts weather enum names. `stalls` maps normal stall furniture URIs to levels 1 to 3. Other exclusive stalls designated by merchants only serve their bound merchants.

Visitor traffic is calculated by multiplying net worth and total trade volume by the per-mille values `worth_per_mille` and `trade_per_mille` respectively, summing them, taking the cube root, and then adding `adjust_per_mille` divided by 1000. It is adjusted by the percentages for Peaceful, Normal, and Hard in `mode_percent`, and capped at `daily_limit`. The integer part is selected directly, and the fractional part is the probability of one additional visitor. `focus_percent` controls the probability that stall merchants turn toward nearby Hearthlings. Each player separately saves visitors, inventory, funds, and the scheduled arrival order.

`merchants` uses registered merchant identifiers as keys, for example `{"fair:smith":{"category":"artisan","weight":3,"cooldown":2,"kingdoms":7,"tier":1,"forbidden_weather":[],"forbidden_biomes":[]}}`. Bits 1, 2, and 4 of the kingdom mask `kingdoms` represent the Ascendancy, Rayya's Children, and the Northern Alliance respectively. The weight `weight` is a positive integer, and after a visit the merchant skips `cooldown` market openings. Towns with a cunning bonus then multiply the cooldown days by `cunning_cooldown_percent`, rounding up. The market alternates between assigning exclusive stalls and normal stalls. Normal stalls are assigned starting from the highest level and cannot be below the merchant's `tier`. Active invitations use a separate stall call cooldown.

`categories` lists the `id`, `label`, `description`, `icon`, and `min_tier` of normal caravans. Caravans without a category use exclusive stalls. Each town limits the number of paused and encouraged merchants separately for the three levels in `preference_limits`; encouraging multiplies the selection weight by `encouraged_weight`. `event_stops` maps shop edge names specified by the story to full merchant identifiers. Both types of merchant can use clothing sets registered by gender and body layer in `apparel`. A merchant entry's `equipment` is an array of clothing identifiers, and `female` can restrict gender. A named character's `alternates` should list registered candidate models.

`history` controls the recording time for inter-town trade, town and crafter requirements, the number of highest-quality works, the number of practice items, discounts, and origin probabilities. Each merchant's `history_job` references the corresponding job. Trading only takes place after both the player and the host explicitly allow it. Only the local host or dedicated server reads and writes records in `service_market_history`; simulation tests can call `load_trade_towns` directly to provide fictional towns.

Merchants can use `template` to reference existing shop encounter JSON and expand sellable goods according to the categories, materials, selling prices, and quantity ranges in `shop_info.inventory`, together with `max_unique`. `rarity_weights` is used for rarity sampling, and `common_weight` can override the weight of common items for an individual shop. `fine_percent` determines Excellent quality for each item; `sale_percent` and `round_at` determine the selling multiplier and the threshold for rounding up to five gold.

`exhibits` lists shelf models and item attachment points by stall level, for example `{"1":{"parts":[{"key":"fair/shelf.qb#Shop","offset":[0,0,0],"scale":1000}],"slots":[{"offset":[0,1600,0],"turn":0,"size":850,"quality":1,"rarity":1}]}}`. Part scales are in ten-thousandths of a tile. Attachment points and offsets are in thousandths of a tile; `turn` is in milliradians; `size` is the item scale in thousandths; `rarity` is the lowest level index in `rarities`. `effects` lists four effect paths in order: packed up, and open at levels one through three. `stall_delays` gives the setup and teardown delays in milliseconds for each level.

Register a `wanted` array for the merchant, such as `[{"material":"ingot hard_metal","price_percent":150,"quantity":8,"chance":75}]`. Conditions use either `item` or `material`. Entries without `chance` are always selected when their conditions are met; other entries are drawn by percentage, then limited by `max_wanted`. Omitting `quantity` means unlimited quantity. Each item type is settled tier by tier at the highest remaining offer, and different qualities share a quota. The market's `unwanted_percent` specifies the discount at which merchants buy back items of a type they still have in stock.

Register traveler hats using the `traveler_hats` array. For example, `[{"weight":1},{"weight":1,"models":["fair/hat.qb","fair/hat_female.qb"]}]` means a 50% chance of wearing a hat. Omitting `models` means no hat is worn. The two models are for male and female characters respectively, and hats are saved with the lodging journey.

## Guard quests

One-time commissions can use `defence` to establish a guard location upon completion. `title` is the title; `marker` takes a map model path; `ranges` specifies location distance ranges in location order. The activity starts at midnight. `waves` is the number of waves required to complete it; `peaceful_points` is the number of waves advanced by each delivery in Peaceful mode; `interval_hours` is the spawn interval range; `cooldown_hours` is the additional rest time after enemies are cleared. Each entry in `parties` uses `cleared` to specify the applicable inclusive range of completed waves, and `members` maps registered encounter entity URIs to spawn quantity ranges.

Follow-up quests set `arrival.after` to the ID of the initial commission. When `arrival.defended` is `false`, visits only occur during the guard period; when set to `true`, visits only occur after the guard period ends. `defence.recipes` is an array of recipe IDs that must be learned before completing the quest; only recipes this kingdom can learn are checked. If recipes remain unlearned after repelling the final wave, visitors continue to arrive. `defence.invasion_hours` and `defence.guest_hours` restrict the hours, on the hour, for the next wave and for visitor arrivals respectively; both endpoints are inclusive, and ranges may cross midnight. In `briefings`, use the number of waves repelled as keys and announcement text as values.

Commissions with `guests` can define a `guest_gifts` array. Each group uses `rolls` to specify a range for the number of draws, drawing with equal probability and with replacement from the non-empty `items` array of item URIs. When `include_guest` is set to `true`, the current visitor's `reward` is also included in that group's draws. If the return gift group is omitted, one `reward` is always given. Rewards are drawn and saved when the announcement is generated, and issued upon delivery.

Each guest can declare `trick`, including the thought title `label`, mood change `mood`, duration in hours `hours`, crop wilting probability `wither_percent`, and spoilage probability for meat on the ground and in containers `spoil_meat_percent`; both percentages default to zero. Abandonment and timeout are only processed once. If only short-term effects are used, set `mood` to zero.

`trick.effect` takes a description `label`, a status icon path `icon`, a duration range in minutes `minutes`, and a specific `effect` object. Choose parameters according to `effect.kind`.

| Type | Parameters |
| --- | --- |
| `fright` | `courage_percent` and `menace_percent` specify the retained percentages of courage and intimidation respectively |
| `fatigue` | `willpower_percent` specifies the retained percentage of Willpower |
| `fog` | `speed_cap` restricts movement attributes |
| `dance` | Dance when idle; `radius` is the activity radius, from 1 to 16 tiles |
| `hair_dye` | `colors` lists candidate hair color material JSON paths; applies to human Hearthlings |
| `shower` | `models` takes candidate QB paths; `interval` takes an interval range in minutes. `height`, `radius`, and `scale_percent` are the falling height, landing area, and model scale percentage respectively. Up to 128 models per event |

## Returning caravans

Add `return_routes` at the top level of `encounter_defs` to arrange separate return-visit offers for that kingdom. Normal shops still visit according to their original schedule. No goods are collected when an offer is first accepted. On the agreed day, the merchant temporarily receives the complete batch of goods, and the reward is exchanged after the trade is confirmed. Refusing or timing out returns the original items.

```json
{
  "return_routes": [{
    "kingdom": "stonehearth:kingdoms:ascendancy",
    "interval_hours": [96, 192], "skip_weight": 1,
    "trades": [{
      "template": "returning_trader_encounter",
      "weight": 2, "return_days": [1, 6], "deadline_hours": 18,
      "wants": { "stonehearth:food:wheat:wheat_bale": [3, 8] },
      "rewards": { "stonehearth:refined:iron_ingot": [1, 3] }
    }]
  }]
}
```

Each kingdom can have only one returning caravan route. `interval_hours` is the interval in game hours between draws, and `skip_weight` is the weight for not visiting this round. Each time, one offer is selected from eligible offers according to `weight`. `return_days` is the inclusive range of agreed return days, and `deadline_hours` controls the response deadlines for the initial offer and the return visit separately. Selected offers are saved with the town.

`template` comes from the corresponding kingdom's return-visit story and retains the original letter, kingdom, Farmer level, and net worth conditions. `wants` and `rewards` are merged by item URI, and values are inclusive ranges of positive integers. `remove_wants` and `remove_rewards` can specify arrays of template item URIs to remove. When `replace_goods` is true, only this entry's goods list is used. Normal merchants look for goods that exist in town but have not reached their quantity limit. Collectors can use `stock_limit` to set `["fair:helper", 5]`, visiting only when fewer than five of the corresponding item are held.

## Request rules

- `arrival.kingdom` specifies the full identifier of the kingdom receiving the visit. Expansion kingdoms use their own identifiers, and each town is checked separately.
- When `recruit` is true, a successful delivery can admit one Hearthling of this town's race. Delivery cannot be submitted when the population is full; if the camp cannot be reached, the quest and goods are retained. Cannot be used together with `dispatch`.

- `requires` specifies quantities by item; `one_of` takes an array of alternative item URIs, any one of which can be delivered. `prepared_food` specifies the number of cooked food baskets to deliver. At least one of the three types of requirements must be declared. Items are deducted in the order of specific items, alternative items, and cooked food; a single item is never deducted twice. When `keep_items` is true, only the quantity held is checked.
- `rewards` can declare reward items in the same format as `requires`; `gold` is the gold reward. Omitting `deadline_hours` means there is no time limit. After delivery, the same town cannot start the quest again by default; setting `repeatable` to true allows it to be started again. Expired or abandoned quests do not count as completed.
- `on_complete` and `on_failure` can take the full ID of a `story` handler registered in this package. After a successful delivery, abandonment or timeout, the corresponding branch is dispatched at the end of the simulation step; the receiver tells towns apart through `owner`.
- Active requests, completion records, merchant sessions and staged items are all saved with the world. On loading, definitions and references are checked; catalog indexes aren't used as identifiers across saves.
- `welcome` uses the reward item format and is only issued the first time this town accepts the commission. Abandoning, timing out, or accepting it again does not reissue it. `upgrade` accepts a pair of furniture URIs: the original piece to be installed, followed by the new completed piece. On delivery, the game checks that the original piece has been built in this town and has not been stored or moved, then upgrades it in place. The target must be decorative furniture with the same footprint. Other delivery requirements can be omitted when only upgrading furniture.
- In `guests`, you can specify multiple sets of `speaker`, `portrait`, `model`, and `reward`, which are the visitor's name, portrait path, QB model path, and return gift item URI respectively. One visitor is chosen each time the commission is issued, and the return gift is given after delivery. Portraits are used to restore the selected visitor and must be unique within the same commission.

## Cooperative caravans and reputation

Add `trade_campaigns` at the top level of `encounter_defs`. Each record uses `after` to specify a one-time initial commission from this package and `title` to specify the caravan name. `routes` uses the returning caravan format, with one table per kingdom. Cooperative routes are independent of regular return visits and open only after the initial commission is completed. Only one agreement can be active at a time.

| Field | Description |
| --- | --- |
| `delay_hours` | Waiting range before the first offer |
| `cooldown_hours` | Additional wait after a completed trade, refusal, or expiration, added to the route's `interval_hours` |
| `milestones` | Mapping from reputation thresholds to this package's `story` handlers, such as `{"4":"fair:reward","10":"fair:reward"}`. Crossing a threshold triggers only once; offers stop after the highest threshold is reached |
| `routes[].trades[].min_reputation` | Minimum reputation required for this trade to be eligible for selection; at least one must be 0 |
| `routes[].trades[].points` | Positive integer reputation gained after final delivery confirmation; temporary holding, returns, and refusals do not award reputation |

Use `QUERY("trade_reputation", "fair:shipment")` to query this town's accumulated reputation for the corresponding initial commission. Use `QUERY("crop_known", "wheat")` to query learned crops. Story handlers can call `UNLOCK_CROP` (361) to teach a crop; the parameter `a` is the crop's short key. Teaching a crop repeatedly or using an invalid key prevents that callback's commands from being submitted; query first before using it.

## Walking, receiving visitors, and temporary camps

Register walking characters in the `visitors` array of `encounter_defs`. Merchants use `model` to point to the model path shown below; commissions reference the same path through `actors` or a candidate visitor's `guests[].model`. Announcements can still be interacted with directly, and you can also select a character to open the corresponding shop or quest. Town ownership is determined by the player who invited them or triggered the event.

```json
{
  "model": "fair/entities/npc/teacher.qb",
  "rig": "stonehearth/data/rigs/entities/humans/skeletons/male.json",
  "population": "human_npcs", "gesture": "emote_reservation",
  "speed": 70, "scale_millis": 100,
  "spawn_range": [25, 50], "depart_minutes": 120
}
```

The animation catalog of `rig` should include `idle_breathe.json` and `run.json`. The greeting animation `gesture` can be omitted. Speed uses character attribute units, and render scale is given in thousandths. Weather rules use `population` to identify affected groups. Entrance distance is an inclusive range within 1 to 64 tiles; when the exit path is blocked, the maximum game minutes specified by `depart_minutes` are used. Candidate visitors can set `refusal_minutes`, such as `[180, 210]`, to linger for a random duration within that range after a commission is refused or expires.

Set `camp` on follow-up commissions that contain `arrival.after` and a fixed `actors`. After the prerequisite commission is completed, visitors go to the same reachable ground to camp. Each member uses one `anchors` position in array order. Horizontal offsets of temporary decorations and positions cannot overlap; `turns` ranges from 0 to 3, representing multiples of a quarter turn. Decorations are removed when the commission ends and cannot be used as production materials.

```json
{
  "camp": {
    "spawn_range": [120, 180],
    "anchors": [[-2, 0]],
    "pieces": [
      { "model": "stonehearth/entities/decoration/firepit/firepit.qb", "offset": [0, 0], "turns": 0 }
    ]
  }
}
```

## Visitors and expeditions

Add the following fields to a commission to automatically arrange visitors once the town meets the conditions. Character models and portraits use full paths in the virtual file system.

```json
{
  "arrival": {
    "min_day": 8, "hours": [5, 10], "season": 2,
    "job": { "job": "stonehearth:jobs:mason", "job_level": 2 },
    "after": "fair:shipment",
    "delay_hours": [12, 24], "retry_hours": [48, 72]
  },
  "actors": ["fair/entities/npc/teacher.qb"],
  "portrait": "fair/images/teacher.png",
  "dispatch": {
    "seat": { "job": "stonehearth:jobs:mason", "job_level": 2 },
    "hours": [36, 60], "xp": 100
  }
}
```

- `arrival` requires a waiting range `delay_hours` and a retry visit range `retry_hours`, in game hours. Other conditions are optional. `min_day` starts at 0 on the day the town makes camp. `min_worth` sets the town's minimum net worth. `season` takes 0 to 3 for spring, summer, autumn, and winter. `hours` limits the hour range for the first departure. `after` requires the same town to have completed the corresponding commission. `job` specifies the job and minimum level required in the town.
- When only `requires` is used to specify the delivery list, you can set `"require_stock": true`; enough items must be available both at departure and on arrival. Bad weather delays visits. Waiting times are saved with the town, and the time limit starts after arrival. Commissions with `arrival` are initiated by the game clock and cannot be initiated directly from a panel or story node.
- After declaring `dispatch`, delivery opens a character selection screen. The host checks job levels and current status; after confirmation, the Hearthlings leave town but retain their population slots. Job experience is awarded when they return, then the commission is marked complete and triggers `on_complete`. Issue other rewards for dispatch commissions in the callback; `gold` and `rewards` cannot be specified at the same time.

## Triggering through story nodes

You can trigger merchants or commissions directly in `data/settlement_events.json`. A commission's `wood` specifies the amount of wood, and `placed` specifies the identifier of furniture that must already be placed; this furniture is not removed upon delivery. A commission's `on_complete` can call a handler from this package.

```json
[
  { "id": "fair:arrival", "min_day": 2, "action": { "type": "merchant", "merchant": "fair:smith" } },
  { "id": "fair:request", "after": ["fair:arrival"], "action": { "type": "delivery", "quest": "fair:shipment" } }
]
```

### API level 6 campaign nodes

Set `campaign.kingdom` to point to a kingdom in this package that has registered `progression`. Nodes execute once per town. The outer `after` requires all preceding nodes to be completed; `campaign.any_after` requires at least one. Announcements with options must be answered, and battles require defeating the specified leader or clearing the encounter party. Delivery nodes complete when the commission is issued; to wait until delivery finishes, the following node must specify both `after` and `campaign.delivery`, where the latter is an array consisting of the commission identifier and whether it succeeded.

- `campaign.peaceful` distinguishes between peaceful and combat branches. `jobs` specifies minimum levels by job identifier; meeting the requirement for any one job is sufficient. `placed`, `unless_placed`, `active_delivery`, and `shrine` check placed items, unplaced items, commissions still in progress, and shrine routes respectively.
- `campaign.delay` is the minimum and maximum number of game minutes; a value is drawn and saved once when the conditions are met. Use `hour` to restrict delivery times.
- `bulletin` can specify `portrait`. Use the `tier` of `town_choice` to invite a promotion, and the `items` and `recipes` of `grant` to give items and unlock recipes. Recipes must enable `manual_unlock`. `reembark` delivers an invitation to set out again.
- The object of the same name in `battle` specifies `title`, `description`, `distance`, `guards`, and `attackers`. The first defender is the leader; use `leader_model` to specify a registered visitor model. `camp` selects the war gong camp; `attack_delay` and `interval` are measured in game minutes. Periodic raids can use `campaign.first_raid` to check whether combat nodes and the first wave have been repelled.
- The object of the same name in `settler` specifies `name`, `race`, `female`, `job`, and `level`, and can additionally include `allowed_jobs`, `equipment`, `traits`, `attributes`, and the pet identifier `companion`.

## In-world encounters

Use `mixintos` to add to `sh_core:creature_combat`. The entities and tuning below need to be registered in the mod. Identical forms can share tuning. Loot first uses `loot_drops` from the tuning, or the entity's `components.stonehearth:loot_drops` if that is absent.

```json
{
  "spawns": {
    "quarry:clay_golem": {
      "role": "little_stone_golem",
      "tuning": "quarry:weak_golem",
      "entity_model": true
    }
  }
}
```

`role` can be `wolf`, `entling`, `alligator`, `stone_golem`, `little_stone_golem`, `zilla`, `skeleton`, or `zombie`. When `entity_model` is enabled, the default QB, skeleton, idle animation, and running animation are read from the entity. The first group of models supports `one_of`, choosing an appearance deterministically from the entity ID. The global `spawn_chance` can specify multipliers for Peaceful, Normal, and Hard; hostile spawning is always disabled in Peaceful mode.

After enabling entity models, `idle_clip` and `run_clip` can specify the full resource paths for idle and running animations respectively. Additional outfits specify an item URI with `outfit` and a model variant with `outfit_variant`, reading `default` by default. Clothing and the body share a skeleton. A combat template's `equipment` determines weapons and defensive actions, and `loot_drops` can reference nested loot bags. Encounter templates can use `military_strength_effect` to adjust attributes based on the attacked town's military strength; like `net_worth_effect`, these fields use `per` and `increase_by`, and the same template allows only one scoring source.

Place the following entry in a harvesting or mining drop group. After it is selected, the difficulty multiplier is applied; when `depth_bias` is enabled, the value is then divided by `1 + (海拔 / 40)³`. `override_spawn_chance_multiplier` can specify a multiplier for this entry. The host chooses an empty tile near the site and notifies only the gatherer's town. Yield multipliers do not spawn additional enemies. Letters have no site coordinates and only send items and currency.

```json
{
  "type": "spawn",
  "uri": "quarry:clay_golem",
  "weight": 1,
  "options": {
    "hostile": true,
    "depth_bias": true,
    "bulletin": { "title": "采石场出现了魔像" }
  }
}
```

Native callbacks can use `QUERY("encounter_registered", uri)` to query registration. The two text parameters of `SPAWN_ENCOUNTER` (360) are the entity identifier and an optional prompt title; the integer parameter is a Hearthling ID in this town, and 0 uses the callback's Hearthling. One callback allows one encounter. In Peaceful mode, when there is no standing position, or when ownership does not match, it returns 0 and the current submission is discarded.

## Native API

Put write commands in simulation-side callbacks; put this package's local name in `a` and leave `b` empty. Accepted returns 1, conditions not met returns 0, invalid format returns `INVALID`. Nothing is committed until the callback succeeds.

| Operation | `a` | `n` |
| --- | --- | --- |
| `OPEN_MERCHANT` | `smith` | 0 to choose the location automatically, or the ID of the bound stall |
| `START_DELIVERY` | `shipment` | 0 |
| `SUBMIT_DELIVERY` | `shipment` | Entity ID of this request |
| `ABANDON_DELIVERY` | `shipment` | Entity ID of this request |

The same callback submits at most one delivery or abandonment, and can't use `TAKE`, `CHANGE_GOLD` or `MACHINE_PULL` at the same time. Starting and submitting should be two separate calls. Before delivery, check this package's definitions, the current instance ID, ownership and actual progress; repeated requests can't get a second reward.

| Query | How to use |
| --- | --- |
| `QUERY traders`, `QUERY quests` | Number of visits and active quests in this town, including base-game content |
| `QUERY can_invite`, `QUERY can_start_delivery`, `QUERY delivery_completed` | Put the full definition ID in `b`; checks automatic invitation conditions, acceptance conditions and completion records respectively |
| `QUERY story_day`, `QUERY story_choice` | Put the full settlement event node ID in `b`; reads the camp day of the last trigger, and the index of the branch the player chose. Returns -1 if there's no record yet |
| `SELECT trader`, `SELECT quest` | Put the full merchant ID or quest tag in `b`, or leave it empty and put the entity ID in `n`. `SELECT_NTH` is also supported to iterate by index in this town |
| Merchant `FIELD` | `id`, `stall`, `gold`, `open`, `minutes`, `offers`. Put the goods-list row number starting from 0 in `n` to read `offer_item`, `offer_stock`, `offer_quality`, `offer_price`. Text fields are `:name`, `:merchant` |
| Quest `FIELD` | `id`, `can_abandon`, `gold`, `ready`, `minutes`, `requirements`. Read `current`, `target` and `met` by requirement row number. Returns -1 if there's no delivery countdown. Text fields are `:tag`, `:name`, `:description` and `:reward` |

`shop_traded`'s `subject` is still `buy` or `sell`, `input` indicates whether it succeeded, and `actor` is the visit ID. The first three of `args[0..3]` are the number of items actually traded, the total amount and the item catalog index. Ledger goods with no corresponding physical item return -1. Quest events reuse the three quest notifications in [Gameplay.md](Gameplay-en.md).

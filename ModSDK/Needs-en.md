# Custom Hearthling Needs

Original Chinese document: [Needs.md](Needs.md)

API 2 lets data packages declare hearthling needs. Normal decay, choosing physical items, reservations, moving, using and recovery are done by the host. DLLs can apply extra effects on events, and can adjust this package's needs inside gameplay callbacks.

## Configuration example

Add `"need_defs": "file(data/needs.json)"` at the top level of the mod manifest. The example assumes the package is named `village` and has already registered single-serving juice and clean water items. The file contents are as follows.

```json
[
  {
    "id": "village:thirst",
    "label": "水分",
    "maximum": 100,
    "initial": 80,
    "decay_per_hour": 5,
    "threshold": 35,
    "critical": 10,
    "consume_ticks": 40,
    "supplies": [
      { "item": "village:juice", "restore": 60 },
      { "item": "village:water", "restore": 40 }
    ]
  }
]
```

Each entry uses this package's full identifier and a non-empty name; names can use `i18n(...)`. Integers satisfy `0 ≤ critical < threshold < maximum` and `0 ≤ initial ≤ maximum`. Decay can be zero; use duration and restore amount are both positive. Each item can only be listed once within a single need. The array can be left empty if recovery is only controlled by a DLL.

- Settled once per whole simulation hour according to `decay_per_hour`; no decay while paused. Golems don't have these needs. Hover the cursor over the health icon in a hearthling's profile to see the current value.
- At or below `threshold`, it has the same priority as eating; at or below `critical`, the same priority as resting when tired. The hearthling first confirms the supply is reachable, then decides whether it can switch work. Alerts and explicit military orders take priority, and rescue can interrupt the using process.
- Only whole physical items on the ground or in usable containers in this town are chosen. At the same urgency, needs and items are chosen in declaration order, then shelf life and distance are compared. If there's no suitable supply, the hearthling continues other work and checks again after a cooldown.
- The hearthling uses one whole item next to the supply. Only the last step consumes it and restores the value; interrupting the task only releases the reservation. There are no hidden effects like pouring cups or returning empty containers. Please define drinks as single-serving items.

## Queries and events

First select a hearthling in this town. Pass the full need identifier as the second text parameter of `FIELD` to read `need_level`, `need_max`, `need_threshold` and `need_critical`. For example, `f.send(FIELD, "need_level", "village:thirst", 0)`. Golems, or needs that can't be found, return `INVALID`.

Authoritative-side callbacks use `f.send(NEED_ADD, "thirst", "", 10)` to adjust this package's need; the C equivalent is `SH_NEED_ADD`. Positive and negative changes are committed in command order after the callback succeeds, and the final value is clamped between zero and the maximum. Panels send player intentions through [UI actions](UI-en.md).

Subscribe to `need_changed` and filter by full identifier. One notification is sent when crossing a level or successfully using an item. A hearthling dropping straight from full to critical only notifies once. Decay within the same level produces no callback.

| Field | Meaning |
| --- | --- |
| `subject`, `owner`, `actor` | Full need identifier, town and hearthling ID |
| `input`, `args[0]` | New value and old value |
| `args[1]`, `args[2]` | Old level and new level. 0 normal, 1 low, 2 critical |
| `args[3]` | Catalog index of the item used this time; −1 for other changes. Items can be queried with `SELECT_NTH`; don't use the index as a persistent reference |

State is saved with the world, and clients only receive synced results read-only. After changing the need catalog, consumables or rules, create a new world. Never call `TAKE` again in a callback for an item that was already consumed this time.

## Hearthling attributes

Need entries can optionally fill in `threshold_effect` and `critical_effect`. When the low or critical threshold is reached, all modifiers of that level apply respectively. For example, `"threshold_effect":{"diligence":-5,"work_rate_pct":-5}`. The two levels are mutually exclusive, and neither applies after returning to a normal value. For timed effects, declare them with `resident` in [status definitions](Combat-en.md); the fields are the same.

- `diligence`, `curiosity`, `inspiration`, `speed`, `courage`, `willpower`, `compassion`, `stamina` and `muscle` are added to the base attributes as points. Querying `FIELD diligence` returns the settled diligence; `FIELD diligence_bonus` returns only the modifiers provided by needs and statuses. Both are returned rounded to the nearest integer.
- `happiness` adjusts the hearthling's mood baseline; the current mood moves toward the target according to the existing stress rules.
- `work_rate_pct`, `experience_pct` and `calorie_burn_pct` are in percentage points, and each is added per stack. Work rate affects construction, mining, gathering and new production batches started by workload, with a minimum of 1% of the original speed. Fixed-duration animations use their original duration. Experience and calorie use have a minimum of zero.
- The fields above use signed 16-bit integers, and are treated as zero if not filled in. Attributes are read by the host from compiled statuses and the current need level; client previews and server settlement share the same rules.

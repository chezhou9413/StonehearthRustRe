# Job AI and Automatic Assignment

Original Chinese document: [Automation.md](Automation.md)

Custom jobs can take on work on their own when idle. In the work Def, the author specifies candidate conditions, priority, devices and output. The Rust scheduler is responsible for choosing work, reserving stations, pathfinding, delivery, interruption and returning materials. To adjust tasks dynamically based on the town's situation, a DLL can write hearthling components in `work_planner`, player actions, story or other events.

To split a job into steps such as moving, operating and settling, see [work steps](WorkSteps-en.md).

## Adding automatic rules to work

In an existing `target: "work"` binding, use the full job alias as `subject`. Extension jobs and base-game jobs use the same mechanism. Below is a fixed-priority rule that can be used on its own; just put it into that work's existing `work` object. It doesn't depend on a planner.

```json
{
  "auto": {
    "stage": "profession",
    "priority": 30,
    "hours": [8, 18],
    "max_active": 2,
    "cooldown_ticks": 400
  }
}
```

If `auto` is omitted, the work can still be assigned directly by a DLL calling `START_WORK`. Automatic and direct assignment use the same work definition and completion handler. Direct assignment also goes through checks for ownership, job, level, idle state, job toggle, alerts, station, path and ingredients. Time window, priority, automatic cooldown, number of workers and stock target are only used for automatic filtering. To restrict players' direct actions, check the corresponding conditions again in the `action` callback.

| `work.auto` field | Usage |
| --- | --- |
| `stage` | Required. `profession` tries after professional tasks such as workshop orders and animal care, and before general gathering and hauling. `idle` tries when regular work wasn't assigned successfully. Evacuation, rescue, alerts, squad orders and so on still take priority |
| `priority` | Required. Can be a positive integer, or specify a hearthling numeric field. If the dynamic value is less than or equal to 0, or a required manual component isn't attached, it is disabled |
| `hours` | Optional. `[开始小时, 结束小时]` includes the start and excludes the end. The start is 0 to 23, the end is 0 to 24, and they can't be the same. `[20, 6]` can schedule work overnight |
| `cooldown_ticks` | Cooldown steps for the same hearthling and the same work, default 0. Timing starts after automatic work finishes, is cancelled or is interrupted. It doesn't pass while paused; saves and multiplayer keep the end time |
| `max_active` | Number of hearthlings in this town allowed to start this work automatically at the same time. Manual work already in progress also counts. If omitted, there is no limit |
| `can_level` | If true, only assigns hearthlings who can still level up in their current job |
| `station_from` | Points to a hearthling numeric field; requires an existing `work.station`. 0 means choose automatically; a positive number locks a specific station ID. If the specified station is invalid, the task is skipped |
| `when` | Array of numeric conditions; all must be met at the same time. Each specifies `value` and at least one of `min` and `max`, which are inclusive |
| `maintain` | An item and a positive integer quantity. The item must have a fixed output in `work.outputs`. When the target is reached, automatic starts are skipped |

Within the same stage, hearthlings are tried from highest to lowest actual priority. If priorities are equal, the `work` binding order is used, which is affected by each mod's `before`, `after`, binding `priority` and load order. If work is occupied, materials are missing or conditions aren't met, other candidates are tried. Rules are judged when the order is accepted. Changing weights or ending the work time window doesn't automatically cancel work in progress; use `CANCEL_WORK` to interrupt immediately.

## Using components to control hearthling choices

Suppose a carpenter's component stores a station and a practice priority; the sawing work can then be configured to restock based on inventory.

```json
{
  "stage": "idle",
  "priority": {"component": "training", "field": "saw_priority"},
  "hours": [8, 18], "cooldown_ticks": 400, "can_level": true,
  "station_from": {"component": "training", "field": "station"},
  "when": [{"value": {"component": "training", "field": "enrolled"}, "min": 1}],
  "maintain": {"item": "stonehearth:furniture:simple_wooden_chair", "count": 2}
}
```

Numeric fields must belong to a hearthling component that matches the job. Local names use this package's namespace; full names can reference fields from other packages. Only the owning package can write a component. Unknown jobs, undeclared numeric fields, invalid time windows and wrong stock targets are reported with the work identifier at load time. For field types and defaults, see [entity components](Components-en.md).

### Town planner

```json
{
  "id": "my_pack:plan", "target": "work_planner", "method": "plan",
  "subject": "stonehearth:jobs:carpenter", "params": [6, 20, 10, 0]
}
```

The planner is called by single-player, the host or the dedicated server. Each binding is called once every two seconds of simulation time for each town that has matching hearthlings. `owner` is the town ID, `actor` is 0, and `input` is the number of matching hearthlings. `subject` is the job alias; if empty, all hearthlings in the town are counted. `input` doesn't represent the number that can be assigned right away.

Use `QUERY town_citizens` and `SELECT_NTH citizen` to iterate through this town, filtering by job or `COMP_HAS`. You can query wood once when there are enrolled hearthlings, and only call `COMP_SET` for hearthlings whose score changed. Different planners settle in binding order, and later handlers can read changes committed earlier. Component writes take effect on the next assignment round.

### Materials and restocking

The same automatic assignment round records in-progress tasks per town. Materials that have been ordered but not yet reserved are deducted from the allocatable amount; materials that are reserved, picked up or delivered aren't deducted again. Actual pickup still reserves item by item. If other gameplay uses up supplies or paths change, work may be interrupted and materials returned.

Stock targets are calculated from physical items that can be picked up, unclaimed needs of mod work in progress, and expected fixed output. Expected output is counted from `outputs`; future output from ordinary workshops, output temporarily added by DLLs, and yield patches aren't included in the prediction. The target controls whether the next batch starts; the last batch can exceed the target.

## Querying through UI and DLLs

All three queries use `f.send(操作, "saw", "", 居民编号)`. The work name is this package's local name, and the hearthling must belong to this town. The C header uses the `SH_` prefix.

| Operation | Result |
| --- | --- |
| `AUTO_PRIORITY` | The currently configured score, without considering time window, station or stock |
| `AUTO_WAIT` | Simulation steps left in the automatic cooldown. Use `QUERY ticks_per_second` to convert to simulation seconds |
| `AUTO_STATUS` | Feasibility of this work. Uses the [status codes for manual work](Gameplay-en.md), plus the automatic conditions below. The preview doesn't lock people or devices, and other work may still take priority |

`WORK_MANUAL` means there are no automatic rules, `WORK_DISABLED` means the priority is turned off, `WORK_OFF_SHIFT` means the time window doesn't match, `WORK_COOLDOWN` means cooling down, `WORK_LIMIT` means the parallel worker limit is reached, `WORK_SATISFIED` means the stock target is met, and `WORK_CONDITION` means growth or component conditions aren't met.

After selecting work, you can query the rules with `FIELD automatic`, `cooldown_ticks`, `max_active` and `:auto_stage`. `max_active` of 0 means no limit is set. If a stock target is set, `FIELD maintain` reads the quantity and `:maintain` reads the item URI. After selecting a hearthling, `FIELD work_automatic` of 1 means it is currently doing automatic work. `args[2]` of the completion callback also provides this flag.

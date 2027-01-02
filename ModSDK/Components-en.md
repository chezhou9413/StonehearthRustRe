# Entity Components

Original Chinese document: [Components.md](Components.md)

A carpenter can have their own practice count, and a chair can keep the signature from when it was made. Component definitions handle fields and default values, and gameplay DLLs read and write these fields during work, events or player actions. Client panels can read this town's data. For full usage, see the [gunner's hit records](gunner/src/lib.rs).

## Declaring components

Add `"component_defs": "file(data/components.json)"` at the top level of the [mod manifest](gunner/manifest.json). Pure data mods can declare components on their own. To write shooting records on hits, see the [combat API](Combat-en.md).

The [component file](gunner/data/components.json) is an array. The two entries below give each carpenter a practice record, and reserve a usage counter on workbenches that can be attached manually.

```json
[
  {
    "id": "my_pack:training", "entity": "citizen",
    "subject": "stonehearth:jobs:carpenter", "automatic": true,
    "defaults": { "numbers": { "lessons": 0, "certified": 0 }, "texts": { "title": "" } }
  },
  {
    "id": "my_pack:bench", "entity": "furniture",
    "defaults": { "numbers": { "courses": 0 } }
  }
]
```

- `id` uses this package's namespace and a local name. Local names and field names must not contain `:` or `/`, and can't be empty or have leading or trailing whitespace. Numbers and text can't share a field name.
- `defaults` declares at least one field. `numbers` are signed 64-bit integers, and the minimum value is reserved for `INVALID`. `texts` are UTF-8 text.
- Hearthling components can specify `race`, using a built-in race name or a full identifier such as `reedfolk:races:reedfolk`. If a job is also specified, both must match.
- `subject` can be omitted. Hearthlings are matched by the full alias of their current job; furniture and physical items are matched by item short key or URI; buildings leave it out. After changing jobs, job components that no longer match are temporarily inaccessible; changing back to the original job lets the existing data be used again.
- `automatic` is off by default, and `COMP_ATTACH` must be called before the first write. When on, matching entities have the default values directly. Reading default values doesn't create a separate save record.

## Selecting entities

First call `SELECT` or `SELECT_NTH`. Rust authors can also use `f.select_entity(ENTITY_OBJECT, id)` or `f.select_nth("object", "", i)`. IDs are used together with their type; indexes start from 0 and are only suitable for iterating within the current callback. A failed selection clears the previous selection.

| `SELECT` of `a` | `QUERY` of `a` | Event kind | Common fields |
| --- | --- | --- | --- |
| `citizen` | `town_citizens` | `ENTITY_CITIZEN` | `id`, `owner`, `level`, `xp`, `:name`, `:job`, `:race` |
| `building` | `town_buildings` | `ENTITY_BUILDING` | `complete`, `voxels`, `placed`, `fixtures`, `installed`, `:name`, `:status` |
| `furniture` | `furniture` | `ENTITY_FURNITURE` | `building`, `object`, `reserved_by`, `quality`, `hp`, `max_hp`, `:uri`, `:name`, `:icon` |
| `object` | `objects` | `ENTITY_OBJECT` | `holder`, `quality`, `index`, `:location`, `:uri`, `:key`, `:name`, `:icon` |

Every entity type provides `id`, `owner` and `x`, `y`, `z`. Numeric fields are queried with `FIELD`; keys with a colon use `read_string`. A workbench selected by `station` can also use furniture components. The furniture fields `building` and `object` are the IDs of the linked building and physical item, or 0 if not linked. `item` selects a catalog definition; data like individual signatures should be read and written through `object`.

### Individual items

- `objects` lists this town's ground items and physical items with their own ID that are in transit, in storage, equipped or deployed. Only items that can match a physical-item component definition need to keep a long-term ID during ordinary crafting and landing. Inventory without individual IDs, abstract reserves, and each unit in a stack can't be selected individually.
- When `:location` is `ground`, `holder` is the current ground ID. `storage`, `installed` and `bench` correspond to container, furniture or workbench IDs; a temporary station may be 0. `hand`, `pack`, `gear` and `golem` correspond to hearthling or golem IDs. To track an item, save `id`; hauling changes `holder`.
- Intermediate states such as trade escrow, delivered ingredients and installation reservations aren't guaranteed to be selectable. Components are kept while the physical item still exists. Records for items that were consumed or destroyed are cleaned up periodically. Moving furniture directly transfers furniture components. Attributes that should be kept when taken back to storage and installed again should be written to `object`.
- Both ordinary workshops and mod work pass the crafter `craft_completed` and job `actor` through `subject`. If `args[2]` is 1, there is a physical item; `args[1]` is the item catalog index; `args[0]` is the selectable physical item ID, where 0 means no usable ID. If handling is delayed, check the selection result again.

## Recipe quality

A recipe category in the workshop catalog can declare `recipes` next to `"sh_core:quality_scale": {"component":"foundry:training","field":"metal","maximum":10000,"bonus_percent":100}`. The component must be an automatic hearthling component that applies to this job, the field must be numeric, and `maximum` must be a positive integer. The host clamps the finisher's field value between zero and the maximum, and proportionally boosts the base weights of non-normal qualities. In this example, at full value the base weights are doubled. Once a recipe uses this multiplier, it no longer adds the multiplier for exceeding the recipe level; it still uses the probability table for the job level and the inspiration bonus. Workshop previews and settlement read the same values. If not declared, the base-game rules stay.

Combined with `craft_batch_completed` and the hearthling's `diligence` field, proficiency can be updated after each production batch; the increase takes effect from the next batch.

## Reading and writing fields

The columns in the table below correspond to `f.send(op, a, b, n)`. Empty string parameters are passed as `""`, and unused numbers are 0. C/C++ constants have an `SH_` prefix; see the [header](include/sh_mod.h).

| Operation | `a` | `b` | `n` | Return or effect |
| --- | --- | --- | --- | --- |
| `COMP_HAS` | Component | | | Returns 1 if attached; 0 if unknown, not matching or not attached |
| `COMP_GET` | Component | Numeric field | | Returns the field value; `INVALID` on failure |
| `COMP_ATTACH` | Component | | | Attaches; keeps current values if it already exists |
| `COMP_REMOVE` | Component | | | Removes a manual component; automatic components are reset to defaults |
| `COMP_SET` | Component | Numeric field | Value | Sets the value |
| `COMP_ADD` | Component | Numeric field | Increment | Signed addition; fails on overflow |
| `COMP_TEXT` | `组件/字段` | Text | | Sets text |

Local names belong to the executing package by default. Other packages can read data with a full name like `my_pack:training`. Writes are only allowed to this package's own components. To read text, use `f.read_string(":component/my_pack:training/title")`; empty text and missing fields both give zero length, so check optional dependencies with `COMP_HAS` first.

```rust
//在权威端的完工回调中操作已经选中的工作台。
unsafe {
    if !f.select_entity(ENTITY_FURNITURE, f.args[0] as u32) { return ERROR; }
    if f.send(COMP_ATTACH, "bench", "", 0) != 1 { return ERROR; }
    if f.send(COMP_ADD, "bench", "courses", 1) != 1 { return ERROR; }
    let Some(total) = f.component("bench", "courses") else { return ERROR };
    f.send(LOG, &format!("工作台已完成 {total} 次练习"), "", 0);
}
```

A value just written can be read in the same callback. Successful write commands return 1; undeclared fields, wrong types, unauthorized access and overflow cause the pending component and gameplay commands of this call to be rejected together. The callback must return `CONTINUE` to commit. Later handlers see the previous handler's results in the determined order.

## Listening and interface

Declare handlers in the DLL binding table. `component_changed`'s `subject` can filter by full component name. `object` windows can filter by item URI.

```json
[
  {
    "id": "my_pack:certificate", "target": "component_changed", "method": "certificate",
    "subject": "my_pack:training", "params": [3, 0, 0, 0]
  },
  {
    "id": "my_pack:chair", "target": "ui", "panel": "object", "method": "chair",
    "subject": "stonehearth:furniture:simple_wooden_chair", "label": "木匠署名"
  }
]
```

- The event passes the owning town `owner`, entity ID `actor`, entity kind `args[0]` and full component name `subject`. `input` is `COMP_ATTACHED`, `COMP_UPDATED` or `COMP_REMOVED`. Updating an automatic component or resetting its overridden value both count as `COMP_UPDATED`.
- One commit sends at most one change notification for the same component on the same entity, and none if the final value is the same. Notifications are dispatched on fixed simulation steps; new notifications produced while handling a notification wait until the next step. Events read the current value. Before granting a title, you can check `certified` to avoid giving the reward twice. Defaults taking effect automatically and cleanup when entities are destroyed don't send attach or remove notifications.
- The [UI](UI-en.md) can read components. Player actions should be handed to the authoritative side through `UI_ACTION`, which checks the target and conditions again. For `building`, `furniture` and `object` windows, `actor` is the building, furniture and physical item ID respectively.
- Component values are saved with the world, and multiplayer syncs by changed entities. Saves validate the bindings and field types of existing components, and allow adding fields or adjusting defaults. Client and server still need to use the same definitions and load order.

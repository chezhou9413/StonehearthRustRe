# Building Materials and Building Brushes

Original Chinese document: [BuildingMaterials.md](BuildingMaterials.md)

Building materials use the same material expression to link the resource table and the brush table. The fragments below assume `marsh:resources:reed_bundle` is already an item that can be obtained from harvesting or production, and that its entity's `stonehearth:catalog.material_tags` contains `reed` and `resource`. The item and icon paths are provided by the mod.

Merge the two tables in the mod's `manifest.json`.

```json
{
  "mixintos": {
    "stonehearth:data:resource_constants": "file(data/materials.json)",
    "stonehearth:build:brushes": "file(data/brushes.json)"
  }
}
```

## Defining how many cells one material can lay

In `data/materials.json`, provide a complete set of resource fields for each building material. Resources that have builder icons take part in building-material compilation. Ordinary stackable resources don't need to provide these two icons.

```json
{
  "resources": {
    "reed resource": {
      "name": "芦苇束",
      "icon": "/marsh/images/reed.png",
      "builder_icon": "/marsh/images/brush_reed.png",
      "builder_icon_hover": "/marsh/images/brush_reed_hover.png",
      "default_resource": "marsh:resources:reed_bundle",
      "stacks": 120
    }
  }
}
```

- `default_resource` points to an already registered item. Sites also accept substitutes that have all the tags in the expression. Demolition returns the default item according to the recycling ratio, and any remainder less than one piece is kept as leftover material.
- `stacks` is how many cells one piece can lay, an integer from 1 to 65536. Different materials are priced separately. In the example, 121 cells need 2 pieces; if there is 1 cell of usable leftover, only 1 more piece needs to be picked up. Reserved items and items already picked up are each deducted once.
- The optional `auto_queue_crafter_job` takes an existing job alias; when automatically ordering at construction start, the number of batches is calculated from that job's recipe that makes the default item. `builder_sound_uri` can specify the sound played when the designer uses this material.

## Assigning brushes to building materials

In `data/brushes.json`, group by building part and full material expression. The same color or pattern can be used for several building parts, but it must keep the same building material assignment.

```json
{
  "always_available": {
    "reed resource": {
      "colors": {
        "#C7AA63": { "display_name": "晒干的芦苇" }
      }
    }
  }
}
```

`always_available` provides a common palette for walls, columns and blocks. `wall`, `column` and `voxel` each add dedicated brushes. Stairs use the block palette, and floors and roads also use the `pattern` in `patterns`. Roofs read `roof` separately, and the URI of a roof pattern must point to a QB file that follows the roof matrix layout.

To make an existing brush be paid for with a different building material, remove the original key inside the old group's `colors` or `patterns` with `"mixintypes": { "#C7AA63": "remove" }`, then declare the brush in the new group. If two materials need to share the same color, you can explicitly add the full tag to the new group's key, such as `#C7AA63@reed resource`. Preset blueprints should also use the corresponding full brush keys.

## Blueprints, saves and multiplayer

Wood, stone, clay and clay brick keep numbers 0 to 3. Extension entries are sorted by the merged material expression, and mod data always references them by tags and URIs. Custom templates save extension tags, and when read they are matched again against the mods enabled this time. If a material actually used is missing, that template is skipped and the reason is logged.

Town saves and both sides in multiplayer need the same building material order, default items, applicable items and cells per piece. Brush assignment and automatic-order jobs also take part in multiplayer definition validation.

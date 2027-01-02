# Panorama Data Panel

Original Chinese document: [README.md](README.md)

This adaptation retains the original package's namespace, dictionaries, and state definitions, and rewrites the DLL using API 13 based on the public panels and operations. The original archive did not include the inspector's Rust source code. The current implementation can be viewed item by item in `src`.

Copy the `sh_inspector` directory into the game's `mods`, verify its source, then enable and trust it in Mod Manager. Enter a map and open "Panorama Data Panel" from the mods menu. The catalog can be searched by name, category, or URI, and sorted by attack, value, range, charm, or nutrition. Select a quality to view a preview, or switch to "Scene instances" to view existing Hearthlings, pets, livestock, visitors, buildings, furniture, and tracked objects. Previews only show the range of possible stat counts; check the actual object to see its specific stats.

On a Hearthling card, click "Hearthling details". When inspecting enemies, buildings, furniture, or ground objects, turn on the corresponding data toggle in "Mod Panel", then select the target. After closing the details window, selecting a target next time only shows brief data in the selection panel.

## Creating and inspecting

Only the local host with developer mode enabled can use these features. Dedicated servers and clients can only use the queries each is allowed to use. We recommend editing in a dedicated copy of a town.

1. Select quality and quantity in the item catalog. Furniture can be installed directly; normal items can be placed as ground drops.
2. Drag items from the item grid to the loot pool below, adjust quantity and quality, then switch to the monster catalog. Selected drops are added on top of the original drops.
3. After selecting a unit, fill in only the values you want to override under "Specify unit attributes". Click the map to place units; you can place repeatedly or cancel. Result messages reflect the host's actual processing.
4. The job catalog can add a Hearthling with the corresponding job. "Edit Hearthling or equipment" in the Hearthling panel lets you edit the three attributes, health, job, needs, and worn equipment. Enter the three attributes as `[思维,体魄,精神]`.
5. Under "Debug rules", you can adjust damage, armor penetration, free crafting without materials, and damage numbers. Turning off developer mode restores the session rules; entities already created, completed excavations, and attributes already written are retained.

See the [API 13 development guide](../API13-en.md) in the SDK for APIs and fields.

# Frontier Walks

Original Chinese document: [README.md](README.md)

A standalone native mod for the Stonehearth reimplementation, compiled with the API 13 SDK and retaining the batch map layer entry point. The matching client and server use multiplayer protocol 47. After extracting, place the `frontier` folder in the game's `mods` directory. In Mod Manager, verify its source, trust it, and enable it, then reload the map.

Pan the camera outside town, or enter walking mode on the surrounding ground. Hills are generated from the world seed and the height of the town's edges, and areas can be released after the camera leaves. The boundaries for Hearthling work assignments, construction, and mining in the original town remain unchanged. This mod does not save edits made in the wilderness and does not change the original terrain in town saves.

Compile this package with the same version of the ModSDK by running `cargo build --release --locked`. Place the platform-specific dynamic library in `bin`, naming it `frontier.dll`, `frontier.so`, or `frontier.dylib` depending on the platform.

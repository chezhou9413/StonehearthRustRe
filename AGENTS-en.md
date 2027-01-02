# Stonehearth Rust Development Guidelines

Original Chinese document: [AGENTS.md](AGENTS.md)

## Development and packaging

- After finishing each round of changes the user asked for, by default run `pwsh -File .\scripts\package.ps1 -Install`. This builds the release version, overwrites the project's runtime files, creates the installer, and upgrades the playtest registered in Windows in place. If Inno Setup 6's ISCC.exe is not on PATH, pass the local compiler path with `-Iscc`. If the user asks for something different, follow that request for that round.
- After installing, check the version and program files, and keep saves, settings, resource paths, player mods and trust settings. Installation does not start the game automatically, and it does not force-close a running game or server.
- Keep only the current `StonehearthRustRe.exe` and `sh_server.exe` in the project root. Keep build caches, parallel collaboration copies and historical backups outside the project, so programs and folders from different batches don't pile up inside it.
- When updating core gameplay data, check that the programs in the root folder can read the new definitions. If fields change in an incompatible way, update the client, the dedicated server and the matching data together, so an old program never reads incompatible new data directly.

## Base game and mods

- Base-game content is maintained separately as `assets/core` in `sh_core`. The original gameplay JSON is stored in packages under `assets/core/definitions`, keeping the original namespaces and relative references. Building, installing and running never import gameplay tables from the local original game folder. The read-only mount of the original game is only used for art, audio, dictionaries and building blueprints. Player extensions go in `mods/<命名空间>` and share the manifest, definition loading, validation, override and patch mechanisms with the base game.
- When developing new gameplay, first separate general simulation mechanics from specific content. Items, recipes, job content, events, numbers, categories, replaceable behaviors and resource references should be definitions wherever possible. Reuse existing original-game data where it fits, and avoid maintaining one set of numbers in Rust and another in the core mod.
- Stable namespaces and definition identifiers are used for references across packages. At load time, definitions are merged, validated and compiled into Rust types, indexes and lookup tables. Scripts can adjust definitions in bulk during loading, and during runtime can subscribe to events and submit commands, which lets authors change gameplay deeply. There is no need for an engine architecture compatible with the original game's pure Lua.
- High-frequency operations such as pathfinding, job assignment, production and inventory settlement, physics and rendering stay in Rust. Avoid calling scripts every frame, for every hearthling or for every voxel, and don't read files, parse JSON or repeatedly parse identifiers inside those loops. Reuse existing events, scripts and data catalogs first, and extend them according to actual gameplay needs.
- When gameplay data is involved, the client and the dedicated server share the same loading process. Module order, definition references in saves and multiplayer consistency checks need to be considered together. Changes to world state are settled by the host or the server.
- When changing existing hard-coded systems, preferably move the content touched by that change into the core mod, keeping the change focused. Systems that haven't been moved out yet are handled gradually as needed.

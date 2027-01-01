# Read-only Mounting of Local Resource Packages

Original Chinese document: [外部资源挂载.md](外部资源挂载.md)

The client and the dedicated server share one path configuration. The external installation only supplies models, textures, animations, effects, fonts, audio, dictionaries and building blueprints. The loader opens archives read-only and builds a file index in memory. Building, installing and starting the game never extract gameplay definitions from the local game folder.

## Core gameplay definitions

[`assets/core/definitions`](../assets/core/definitions) stores the original JSON from base Stonehearth and the two kingdoms. Each of the three ZIP files uses `stonehearth/`, `rayyas_children/` or `northern_alliance/` as its root folder. Each one's `manifest.json` provides aliases and patch relationships. Because the original folder structure is kept, identifiers and relative paths across packages keep working. These files keep the ownership of the original game's content.

The game reads spawn tables, campaigns, terrain, items, jobs, recipes and entity parameters from the core definition packages. External files with the same names will not fill in or override these definitions. To adjust gameplay, you can use `mixintos` or `overrides` in a mod manifest, for example to patch `stonehearth/data/constants.json`. After changing a core definition package, update the client and server together.

## Choosing the installation

Copy [asset_paths.example.json](../asset_paths.example.json) from the project root to `asset_paths.json`, and change `game_assets` to your local install path.

```json
{
  "game_assets": "C:/Program Files (x86)/Steam/steamapps/common/Stonehearth"
}
```

`game_assets` accepts the install folder containing `mods/stonehearth.smod`, the folder containing `stonehearth.smod`, or the main package file itself. Relative paths in the config file are resolved from the project root. Windows paths can be written with forward slashes in JSON.

You can also point to a different local installation for a single launch in PowerShell. The client and dedicated server usages are shown below.

```powershell
.\StonehearthRustRe.exe --game-assets 'D:\SteamLibrary\steamapps\common\Stonehearth'
.\sh_server.exe --game-assets 'D:\SteamLibrary\steamapps\common\Stonehearth\mods\stonehearth.smod'
```

The priority, from highest to lowest, is `--game-assets`, the environment variable `STONEHEARTH_STEAM_DIR`, then the project's `asset_paths.json`. Relative paths on the command line and in the environment variable are resolved from the current working directory. If an explicitly specified main package path is wrong or the main package can't be parsed, startup reports an error. If none of the three is specified, common Steam libraries are checked. If you supply a complete local media folder yourself, the loader recognizes folder mode through `assets/base/data/rigs`. The two dictionaries bundled with the project can't replace the main package.

`STONEHEARTH_ROOT` is used to specify the Rust project's root folder. Please keep the project's data, config, log and save folders, and keep them separate from the game installation.

## Project data and mods

- The base game loads `stonehearth`, [`sh_core`](../assets/core/manifest.json), `rayyas_children` and `northern_alliance` in that order. The three kingdoms share job, population and campaign definitions. If loading fails, pressing `C` keeps these four packages and disables player mods for that run only.
- Please keep `assets/core/` and `assets/base/locales/`. When using the original game installation, the media files for the two kingdoms come from `rayyas_children.smod` and `northern_alliance.smod` in the same folder as the main package. When using a local media folder, the two kingdoms' assets go in `assets/base/data/kingdoms/rayyas_children/` and `assets/base/data/kingdoms/northern_alliance/` respectively.
- Community mods go in the project's `mods/` folder and can be folders or `.smod` files. Enabled/disabled state and order are saved in `mods_config.json`. Enabled mods can replace media through `overrides`; [user dictionaries](../locales/README-en.md) go in `locales/` in the project root.
- The engine does not run Lua scripts when mounting resources. Core gameplay and community extensions can define behavior through [data patches, native DLLs and runtime events](Mod-Event-Rules-and-Scripts-en.md).
- Changing the install path, or replacing permanently loaded fonts, cursors or sound effects, requires a restart. In multiplayer, keep the game data version, enabled mods and their order the same on both ends; the install paths on each machine can be different.

When sharing the project, keep your local path configuration and local media files separately. The installer includes the three core definition packages; the full game archives stay on your computer.

# Contributing to StonehearthRustRe

Original Chinese document: [CONTRIBUTING.md](CONTRIBUTING.md)

You can start by reproducing problems, improving translations, correcting data definitions or submitting code. For large changes involving several contributors, it's a good idea to first describe the game behavior you'd like to change in [Issues](https://github.com/chezhou9413/StonehearthRustRe/issues).

## Where to make changes

| Location | Contents |
| --- | --- |
| `../IronVoxel` (separate private repository) | Voxel world, simulation and pathfinding, rendering, audio, resource reading and writing, and map editor |
| `assets/core` and `crates/sh_core` | Rules, data and native handlers of the base-game mod |
| `crates/sh_assets` | Mounting, manifests, definition merging and load-time validation |
| `crates/sh_sim` | World simulation, hearthlings, workshops, combat, saves |
| `crates/sh_client` | Input, scene submission, audio source selection, and game interface |
| `crates/sh_net` and `crates/sh_server` | Multiplayer synchronization and the dedicated server |
| `crates/sh_mod_api`, `crates/sh_mods` and `crates/sh_patch` | Native API, mod scheduling and the source-patch tool |
| `ModSDK` | Separate developer workspace, C header, manuals and the gunner example |

If you have access to the engine, follow the [source build instructions](README-en.md#build-from-source) to clone both repositories side by side. The game specifies relative paths and exact versions in the root manifest `workspace.dependencies`. `scripts/build.ps1` builds the engine and editor, the game, and the ModSDK in sequence, using their respective lock files. When changing dependencies, check both the game and engine lock files. Do not copy engine source code into the game repository or release packages.

For items, recipes, jobs and adjustable rules, prefer definitions with namespaces. Let high-frequency simulation use data that was compiled at load time. Operations that affect world state are settled by the host or the dedicated server.

## Releases and compatibility

- The main workspace and the separate SDK each declare the release number in `Cargo.toml` in their `workspace.package`. Keep both declarations and their respective `Cargo.lock` files in sync. The installer, main menu, logs and performance reports read the build version.
- Core packages and example packages declare `info.version` in their respective `manifest.json` files. Packages that need native APIs declare their minimum API level in `native.min_api`. The API level is defined by the `API_LEVEL` in the [Rust definition](ModSDK/sh_mod_api/src/lib.rs).
- The [save format](crates/sh_sim/src/save.rs) and the [network protocol](crates/sh_net/src/protocol.rs) are identified by `SAVE_FORMAT_VERSION` and `NET_PROTOCOL_VERSION` respectively. When changing read/write formats or synchronization messages, check both the reading and the writing side.

## Packaging the playtest

Install Inno Setup on Windows, and either add `ISCC.exe` to PATH or give its full path with `-Iscc`. Run the following command from the repository root.

```powershell
pwsh -File .\scripts\package.ps1
```

The installer is written to the `StonehearthRustRe-Release` folder next to the project. Only the installer is distributed; players point it at their own original game assets. To also overwrite the playtest registered on this computer, close the game and the dedicated server first, then add `-Install`. The installer keeps saves, settings, player mods and trust settings.

## Before submitting

Run the following commands from the project root. The public repository checks the standalone ModSDK and the Gunner example. Compilation checks for the engine and game run in the private repository and require two workspaces. None of the compilation checks require original game assets.

```powershell
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'StonehearthRustRe/target'
cargo check --locked --workspace --manifest-path ModSDK/Cargo.toml
cargo check --locked --workspace --manifest-path ../IronVoxel/Cargo.toml
cargo check --locked --workspace
```

- In a PR, describe the behavior before and after the change and what was tested. If saves, multiplayer or the native API are involved, explain the compatibility impact.
- The game and the standalone SDK compile the same `ModSDK/sh_mod_api/src/lib.rs` through their respective Cargo manifests. When updating native APIs, check the C header file and affected examples.
- The project's original content is under the [MIT](LICENSE) license. The three original-game gameplay definition packages under `assets/core/definitions` are marked separately with their source. Before submitting third-party content, confirm what you are authorized to do. Please don't upload complete game archives, local media, third-party mods, private saves, original logs or local build output.
- To report a security problem, use the [private channel](SECURITY-en.md).

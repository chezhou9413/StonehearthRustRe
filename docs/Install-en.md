# Stonehearth Rust Playtest 0.1.18 for Windows x64

Use `StonehearthRustRe-0.1.18-win64-Setup.exe` to install or update the client and dedicated server. For mods, choose **one** of the following bundles. Check downloads against `SHA256SUMS.txt` with PowerShell's `Get-FileHash`.

- `StonehearthRustRe-0.1.18-Mods-win64.zip` includes ACE, Extra Map Options, Firefly Clan and Reedfolk of Reedwick.
- `StonehearthRustRe-0.1.18-Mods-Plus-DragonRider-win64.zip` includes all four mods plus Dragon Rider and its Windroost Isles map.

Install Stonehearth first. The playtest reads models, audio, dictionaries and building templates from your local game. Keep both installations in separate folders.

## Install or update

1. Close the game and dedicated server. Back up the playtest's `saves` folder. **Version 0.1.18 uses save format 13. Start a new town, or use the matching older build and mods to continue a format 12 town.** When backing up or sharing a town, copy its `.shsave` file and the matching `.regions` directory together. The directory appears after terrain changes.
2. Run the Windows setup program and select English. When asked for Stonehearth, choose the folder containing `mods\stonehearth.smod`. In Steam you can find it by choosing **Manage → Browse local files**.
3. Choose a separate folder for the playtest. For an existing installation, confirm the location and use **Update** or **Repair**. Setup preserves saves, settings, mods and trust preferences.
4. Open **Stonehearth Rust Playtest** from the Start menu. To change languages, go to **Settings → System → Language**, select a language and confirm. Updates keep your existing language preference. If the menus are in Chinese, choose **设置 → 系统 → 界面语言 → English** and confirm.

For a portable installation without the setup wizard or ModSDK, extract `StonehearthRustRe-0.1.18-x86_64-pc-windows-gnullvm.zip` into a separate folder. If the game cannot locate Stonehearth, save [the example configuration](https://github.com/chezhou9413/StonehearthRustRe/blob/v0.1.18/asset_paths.example.json) as `asset_paths.json` next to `StonehearthRustRe.exe` and set `game_assets` to the folder containing `mods/stonehearth.smod`.

The Windows installer and portable build include [Chinese Translation](https://steamcommunity.com/sharedfiles/filedetails/?id=1359505430) by law. The game reads only its Simplified Chinese dictionaries. Personal dictionaries in `locales` still take priority.

## Import Stonehearth blueprints

Open the template list in the building designer and click **Import**. Select templates and confirm. The list opens at `saved_objects/stonehearth/building_templates` in your Stonehearth installation. Drop a JSON file or folder into the dialog, or paste a path and click **Scan**.

Find imported copies under **Custom**. They are saved in `saves/templates`. Deleting a copy leaves the original intact. For legacy designs, open and save them again in Stonehearth’s newer building designer. If a resource is missing, enable the corresponding mod for the Rust edition before importing.

## Graphics and frame rate

Windows defaults to Vulkan. Choose **Stonehearth Rust Playtest (DirectX 12)** in the Start menu to launch with DirectX 12. For a portable installation, run `.\StonehearthRustRe.exe --dx12` or `.\StonehearthRustRe.exe --vulkan` in PowerShell from the game folder. These flags apply only to the current launch.

Save your preferred graphics API under **Settings → Graphics** and restart the game. The frame limit defaults to 120 FPS. Changes take effect when applied. **Uncapped** keeps VSync enabled.

Hover over the bar above the speed controls to see timings for each stage. Press F11 to open the current log and look for `[gpu]` to see the graphics API, adapter, driver information, and frame acquisition, submission and presentation times.

## Optional mods

1. Close the game and server. If updating, move the old folders for the mods you are replacing outside the playtest's `mods` folder. The folder names are `stonehearth_ace`, `extra_map_options`, `swamp_goblins`, `reedfolk` and, for Dragon Rider, `windroost`.
2. Extract the mod bundle **directly into the folder containing `StonehearthRustRe.exe`**. The ZIP includes the `mods` folder. Check that you have `mods\stonehearth_ace\manifest.json` and `mods\stonehearth_ace\bin\stonehearth_ace.dll`.
3. Open **Mod Manager**, rescan and enable the mods you want. Keep the core packages first, followed by **Dragon Rider → ACE → Extra Map Options → Firefly Clan → Reedfolk of Reedwick**. Skip any you don't use.
4. ACE, Extra Map Options and Firefly Clan are version **0.1.1** and run native code. Verify each source before trusting its DLL, including when replacing an existing mod. Reedfolk **0.3.1** and Dragon Rider **0.4.0** require no DLL. Save and reload the configuration, then restart the game and create a world.
5. With Dragon Rider enabled, press F6 on any map, look at open ground and press Q to call Tideshear. Approach and press E to mount. Start a new Windroost Isles map if upgrading from an earlier version of the islands. See `mods\windroost\README.md` for controls.

## Multiplayer

Use the same 0.1.18 build, mod bundle and load order on every computer, including dedicated servers. This release uses network protocol 35 and mod API level 11. Configure DLL trust on each computer. For a dedicated server, save the configuration in the client first, close it, then run `sh_server.exe --language en`.

Client-hosted rooms support 2 to 16 players including the host. A dedicated server has no configured online limit by default (`--max-players 0`). Use `--max-players 16` to allow up to 16 players online. Each world has 255 player town IDs in addition to the server town. Offline towns keep their IDs. Reconnect with your original name to return to your town.

# Stonehearth Rust Playtest 0.1.14 for Windows x64

Use `StonehearthRustRe-0.1.14-win64-Setup.exe` to install or update the client and dedicated server. For mods, choose **one** of the following bundles. Check downloads against `SHA256SUMS.txt` with PowerShell's `Get-FileHash`.

- `StonehearthRustRe-0.1.14-Mods-win64.zip` includes ACE, Extra Map Options, Firefly Clan and Reedfolk of Reedwick.
- `StonehearthRustRe-0.1.14-Mods-Plus-DragonRider-win64.zip` includes all four mods plus Dragon Rider and its Windroost Isles map.

Install Stonehearth first. The playtest reads models, audio, dictionaries and building templates from your local game. Keep both installations in separate folders.

## Install or update

1. Close the game and dedicated server. Back up the playtest's `saves` folder. **This build reads save format 11. To keep playing format 10 towns from 0.1.7, retain the previous build and matching mods.**
2. Run the Windows setup program and select English. When asked for Stonehearth, choose the folder containing `mods\stonehearth.smod`. In Steam you can find it by choosing **Manage → Browse local files**.
3. Choose a separate folder for the playtest. For an existing installation, confirm the location and use **Update** or **Repair**. Setup preserves saves, settings, mods and trust preferences.
4. Open **Stonehearth Rust Playtest** from the Start menu. To change languages, go to **Settings → System → Language**, select a language and confirm. Updates keep your existing language preference. If the menus are in Chinese, choose **设置 → 系统 → 界面语言 → English** and confirm.

## Optional mods

1. Close the game and server. If updating, move the old folders for the mods you are replacing outside the playtest's `mods` folder. The folder names are `stonehearth_ace`, `extra_map_options`, `swamp_goblins`, `reedfolk` and, for Dragon Rider, `windroost`.
2. Extract the mod bundle **directly into the folder containing `StonehearthRustRe.exe`**. The ZIP includes the `mods` folder. Check that you have `mods\stonehearth_ace\manifest.json` and `mods\stonehearth_ace\bin\stonehearth_ace.dll`.
3. Open **Mod Manager**, rescan and enable the mods you want. Keep the core packages first, followed by **Dragon Rider → ACE → Extra Map Options → Firefly Clan → Reedfolk of Reedwick**. Skip any you don't use.
4. ACE, Extra Map Options and Firefly Clan are version **0.1.1** and run native code. Verify each source before trusting its DLL, including when replacing an existing mod. Reedfolk **0.3.1** and Dragon Rider **0.4.0** require no DLL. Save and reload the configuration, then restart the game and create a world.
5. With Dragon Rider enabled, press F6 on any map, look at open ground and press Q to call Tideshear. Approach and press E to mount. Start a new Windroost Isles map if upgrading from an earlier version of the islands. See `mods\windroost\README.md` for controls.

## Multiplayer

Use the same 0.1.14 build, mod bundle and load order on every computer, including dedicated servers. This release uses network protocol 30 and mod API level 8. Configure DLL trust on each computer. For a dedicated server, save the configuration in the client first, close it, then run `sh_server.exe --language en`.

Client-hosted rooms support 2 to 16 players including the host. A dedicated server has no configured online limit by default (`--max-players 0`). Use `--max-players 16` to allow up to 16 players online. Each world has 255 player town IDs in addition to the server town. Offline towns keep their IDs. Reconnect with your original name to return to your town.

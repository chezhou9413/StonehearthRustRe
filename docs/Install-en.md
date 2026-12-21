# Stonehearth Rust Playtest 0.1.13 for Windows x64

Use `StonehearthRustRe-0.1.13-win64-Setup.exe` to install or update the client and dedicated server. The four optional mods come together in `StonehearthRustRe-0.1.13-Mods-win64.zip`. You can check both files against `SHA256SUMS.txt` with PowerShell's `Get-FileHash`.

Install Stonehearth first. The playtest reads models, audio, dictionaries and building templates from your local game. Keep both installations in separate folders.

## Install or update

1. Close the game and dedicated server. Back up the playtest's `saves` folder. **This build reads save format 11. To keep playing format 10 towns from 0.1.7, retain the previous build and matching mods.**
2. Run the Windows setup program and select English. When asked for Stonehearth, choose the folder containing `mods\stonehearth.smod`. In Steam you can find it by choosing **Manage → Browse local files**.
3. Choose a separate folder for the playtest. For an existing installation, confirm the location and use **Update** or **Repair**. Setup preserves saves, settings, mods and trust preferences.
4. Open **Stonehearth Rust Playtest** from the Start menu. To change languages, go to **Settings → System → Language**, select a language and confirm. Updates keep your existing language preference. If the menus are in Chinese, choose **设置 → 系统 → 界面语言 → English** and confirm.

## Optional mods

1. Close the game and server. If updating, back up the previous `stonehearth_ace`, `extra_map_options`, `swamp_goblins` and `reedfolk` folders outside the playtest's `mods` folder.
2. Extract the mod bundle **directly into the folder containing `StonehearthRustRe.exe`**. The ZIP includes the `mods` folder. Check that you have `mods\stonehearth_ace\manifest.json` and `mods\stonehearth_ace\bin\stonehearth_ace.dll`.
3. Open **Mod Manager**, rescan and enable the mods you want. Keep the core packages first, followed by **ACE → Extra Map Options → Firefly Clan → Reedfolk of Reedwick**. Skip any you don't use.
4. The first three mods are version **0.1.1** and run native code. Verify each source before trusting its DLL, including when replacing an existing mod. Reedfolk **0.3.1** requires no DLL. Save and reload the configuration, then restart the game and create a world.

## Multiplayer

Use the same 0.1.13 build, mod bundle and load order on every computer, including dedicated servers. This release uses network protocol 24 and mod API level 8. Configure DLL trust on each computer. For a dedicated server, save the configuration in the client first, close it, then run `sh_server.exe --language en`.

# Stonehearth Rust Playtest 0.1.12 for Windows x64

[Download the Windows installer](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.12/StonehearthRustRe-0.1.12-win64-Setup.exe) · [Release files and checksums](https://github.com/chezhou9413/StonehearthRustRe/releases/tag/v0.1.12)

Install Stonehearth first. The playtest reads models, audio, dictionaries and building templates from your local game. Keep both installations in separate folders.

## Install or update

1. Close the game and dedicated server. Back up the playtest's `saves` folder. **This build reads save format 11. To keep playing format 10 towns from 0.1.7, retain the previous build and matching mods.**
2. Run the Windows setup program and select English. When asked for Stonehearth, choose the folder containing `mods\stonehearth.smod`. In Steam you can find it by choosing **Manage → Browse local files**.
3. Choose a separate folder for the playtest. For an existing installation, confirm the location and use **Update** or **Repair**. Setup preserves saves, settings, mods and trust preferences.
4. Open **Stonehearth Rust Playtest** from the Start menu. To change languages, go to **Settings → System → Language**, select a language and confirm. Updates keep your existing language preference. If the menus are in Chinese, choose **设置 → 系统 → 界面语言 → English** and confirm.

## Optional mods

Use the 0.1.1 builds with this release. Download [ACE](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.7/stonehearth_ace-0.1.1-win64.zip), [Extra Map Options](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.7/extra_map_options-0.1.1-win64.zip) or [Swamp Goblins](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.7/swamp_goblins-0.1.1-win64.zip) separately. Updating the game keeps your existing mod files, so update the mods you use as well.

Extract each mod into the playtest's `mods` folder. Each folder should contain a manifest and a DLL. For example, ACE uses `mods\stonehearth_ace\manifest.json` and `mods\stonehearth_ace\bin\stonehearth_ace.dll`. Keep its `locales` folder with it. When updating a mod, back up the previous folder outside the playtest first.

Open **Mod Manager**, rescan, and enable the mods you want. Keep the core packages first, followed by ACE, Extra Map Options and Swamp Goblins in that order. Skip any you do not use. Native mods execute code on your computer. Verify each source before trusting its DLL, including when replacing an existing mod. Save and reload the configuration, then start a new world.

For multiplayer, install the same 0.1.12 build on all computers, including dedicated servers. This release uses network protocol 22 and mod API level 8. Match content, mod versions and load order. Configure DLL trust on each computer. For a dedicated server, save the configuration in the client first, close it, then run `sh_server.exe --language en`.

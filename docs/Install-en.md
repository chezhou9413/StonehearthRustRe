# Stonehearth Rust Playtest 0.1.25 for Windows x64

Use the [Windows installer](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.25/StonehearthRustRe-0.1.25-win64-Setup.exe) to install or update the client and dedicated server. The mod bundle is optional.

The [six-mod bundle](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.25/StonehearthRustRe-0.1.25-Mods-Plus-DragonRider-win64.zip) includes ACE, Extra Map Options, Firefly Clan, Reedfolk of Reedwick, Prepare Carefully and Dragon Rider with the Windroost Isles map. To verify a download, compare the SHA-256 from PowerShell's `Get-FileHash` with the digest for that file on the [release page](https://github.com/chezhou9413/StonehearthRustRe/releases/tag/v0.1.25).

Install Stonehearth first. The playtest reads models, audio, dictionaries and building templates from your local game. Keep both installations in separate folders.

## Install or update

To upgrade, run the 0.1.25 installer and choose **Update**. Update hosts, clients and dedicated servers together.

1. Close the game and dedicated server. Back up the playtest's `saves` folder. **This build uses save format 14. Start a new town if upgrading from 0.1.21 or earlier. To continue a town saved in format 13 or earlier, use the matching older build and mods.** When backing up or sharing a town, copy its `.shsave` file and the matching `.regions` directory together. The directory appears after terrain changes.
2. Run the Windows setup program and select English. When asked for Stonehearth, choose the folder containing `mods\stonehearth.smod`. In Steam you can find it by choosing **Manage → Browse local files**.
3. Choose a separate folder for the playtest. For an existing installation, confirm the location and use **Update** or **Repair**. Setup preserves saves, settings, mods and trust preferences.
4. Open **Stonehearth Rust Playtest** from the Start menu. To change languages, go to **Settings → System → Language**, select a language and confirm. Updates keep your existing language preference. If the menus are in Chinese, choose **设置 → 系统 → 界面语言 → English** and confirm.

If the game cannot locate Stonehearth, check `asset_paths.json` next to `StonehearthRustRe.exe`. Follow [the example configuration](https://github.com/chezhou9413/StonehearthRustRe/blob/v0.1.25/asset_paths.example.json) and set `game_assets` to the folder containing `mods/stonehearth.smod`.

The Windows installer includes [Chinese Translation](https://steamcommunity.com/sharedfiles/filedetails/?id=1359505430) by law. The game reads only its Simplified Chinese dictionaries. Personal dictionaries in `locales` still take priority.

## Import Stonehearth blueprints

Open the template list in the building designer and click **Import**. Select templates and confirm. The list opens at `saved_objects/stonehearth/building_templates` in your Stonehearth installation. Drop a JSON file or folder into the dialog, or paste a path and click **Scan**.

Find imported copies under **Custom**. They are saved in `saves/templates`. Deleting a copy leaves the original intact. For legacy designs, open and save them again in Stonehearth’s newer building designer. If a resource is missing, enable the corresponding mod for the Rust edition before importing.

## Graphics and frame rate

Windows defaults to Vulkan. Choose **Stonehearth Rust Playtest (DirectX 12)** in the Start menu to launch with DirectX 12. You can also run `.\StonehearthRustRe.exe --dx12` or `.\StonehearthRustRe.exe --vulkan` in PowerShell from the game folder. These flags apply only to the current launch.

Save your preferred graphics API under **Settings → Graphics** and restart the game. The frame limit defaults to 120 FPS. Changes take effect when applied. **Uncapped** keeps VSync enabled.

Hover over the bar above the speed controls to see timings for each stage. Press F11 to open the current log and look for `[gpu]` to see the graphics API, adapter, driver information, and frame acquisition, submission and presentation times.

## Reporting a problem

Choose **Feedback** on the main menu or press Esc and choose **Send feedback**. Describe what happened, preview the report and submit it. You can copy the issue number or open the issue without signing in to GitHub.

Your description, game version and selected system details will be public on GitHub. If you include a log, the game filters the last 96 KiB locally and stores it privately on Cloudflare for 30 days. Select **Crash** after restarting to use `logs/Player.prev.log`. Nothing is uploaded automatically. If submission fails, export a ZIP to `logs/feedback` and check its contents for personal information before sharing it.

If the connection times out, check your network and Windows manual proxy settings or choose **Copy public summary and open GitHub to report an issue**. Sign in to GitHub, paste the summary, add a title and review it before posting. The summary excludes logs. Keep the ZIP private. If the game timed out waiting for a receipt, check the [issue list](https://github.com/chezhou9413/StonehearthRustRe/issues) for your report before posting again.

## Optional mods

**You can keep your 0.1.22 six-mod bundle.** Setup preserves installed mods. For a first installation or to update an older version of ACE, download the six-mod bundle and follow the steps below.

1. Close the game and server. If updating, move the old folders for the mods you are replacing outside the playtest's `mods` folder. The folder names are `stonehearth_ace`, `extra_map_options`, `swamp_goblins`, `reedfolk`, `prepare_carefully` and, for Dragon Rider, `windroost`.
2. Extract the mod bundle **directly into the folder containing `StonehearthRustRe.exe`**. The ZIP includes the `mods` folder. Check that you have `mods\stonehearth_ace\manifest.json` and `mods\stonehearth_ace\bin\stonehearth_ace.dll`.
3. Open **Mod Manager**, rescan and enable the mods you want. Keep the core packages first, followed by **Dragon Rider → ACE → Extra Map Options → Firefly Clan → Reedfolk of Reedwick → Prepare Carefully**. Skip any you don't use.
4. ACE, Extra Map Options and Firefly Clan are version **0.1.1** and run native code. Verify each source before trusting its DLL, including when replacing an existing mod. Reedfolk **0.3.1**, Prepare Carefully **0.1.0** and Dragon Rider **0.6.0** require no DLL. Save and reload the configuration, then restart the game and create a world. With Prepare Carefully enabled, edit looks, attributes and traits on the roster and choose items and gold on the loadout page.
5. Use Dragon Rider 0.6.0 with the client and server in this build. Press F6, face open ground and press Q for Tideshear or Shift + Q for Emberhorn. Press E to mount Emberhorn. Press R to switch between flame breath and fireballs, then use the left mouse button to attack. Both attacks can destroy terrain and blocks in your own finished buildings. Start a new Windroost Isles map when upgrading from a version older than 0.4.0. See `mods\windroost\README.md` for controls.

## Multiplayer

Use the same 0.1.25 build, mod bundle and load order on every computer, including dedicated servers. This build uses network protocol 45 and mod API level 11. Configure DLL trust on each computer. For a dedicated server, save the configuration in the client first, close it, then run `sh_server.exe --language en`.

Client-hosted rooms support 2 to 16 players including the host. A dedicated server has no configured online limit by default (`--max-players 0`). Use `--max-players 16` to allow up to 16 players online. Each world has 255 player town IDs in addition to the server town. Offline towns keep their IDs. Reconnect with your original name to return to your town.

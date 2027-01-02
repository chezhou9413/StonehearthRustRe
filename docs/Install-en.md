# Stonehearth Rust Playtest 0.1.31 for Windows x64 · Seven-mod edition

If you received a combined distribution ZIP, extract it to an empty folder first. Run the [Windows installer](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.31/StonehearthRustRe-0.1.31-win64-Setup.exe) to install or update the client and dedicated server. The optional seven-mod bundle is unchanged from 0.1.29 and 0.1.30. If you already have it, only the installer is needed.

The [seven-mod bundle](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.31/StonehearthRustRe-0.1.31-7Mods-DragonRider-Orbital-win64.zip) includes ACE, Extra Map Options, Firefly Clan, Reedfolk of Reedwick, Prepare Carefully, Dragon Rider with the Windroost Isles map, and Orbital Support (sh_orbital). To check the files, run `Get-FileHash -Algorithm SHA256 .\*.zip, .\*.exe, .\*.md` in PowerShell and compare the hashes with the [release page](https://github.com/chezhou9413/StonehearthRustRe/releases/tag/v0.1.31) or the `SHA256SUMS.txt` included in the combined ZIP.

Install Stonehearth first. The playtest reads models, audio, dictionaries and building templates from your local game. Keep both installations in separate folders.

## Install or update

To upgrade, run the 0.1.31 installer and choose **Update**. Update hosts, clients and dedicated servers together.

1. Close the game and dedicated server and back up the entire `saves` folder. **Versions 0.1.29 and later use the terrain generation rules from 0.1.27. Buildings in towns created with 0.1.28 may no longer line up with the terrain. Start a new town in 0.1.31 or keep playing the old town with [0.1.28](https://github.com/chezhou9413/StonehearthRustRe/releases/tag/v0.1.28) and its matching mods.** This build still uses save format 15. Start a new town when upgrading from 0.1.25 or earlier. To back up or share a town, copy its `.shsave` file and matching `.regions` folder together.
2. Run the Windows setup program and select English. When asked for Stonehearth, choose the folder containing `mods\stonehearth.smod`. In Steam you can find it by choosing **Manage → Browse local files**.
3. Choose a separate folder for the playtest. For an existing installation, confirm the location and use **Update** or **Repair**. Setup preserves saves, settings, mods and trust preferences.
4. Open **Stonehearth Rust Playtest** from the Start menu. To change languages, go to **Settings → System → Language**, select a language and confirm. Updates keep your existing language preference. If the menus are in Chinese, choose **设置 → 系统 → 界面语言 → English** and confirm.

If the game cannot locate Stonehearth, check `asset_paths.json` next to `StonehearthRustRe.exe`. Follow [the example configuration](https://github.com/chezhou9413/StonehearthRustRe/blob/v0.1.31/asset_paths.example.json) and set `game_assets` to the folder containing `mods/stonehearth.smod`.

The Windows installer includes [Chinese Translation](https://steamcommunity.com/sharedfiles/filedetails/?id=1359505430) by law. The game reads only its Simplified Chinese dictionaries. Personal dictionaries in `locales` still take priority.

## Import Stonehearth blueprints

Open the template list in the building designer and click **Import**. Select templates and confirm. The list opens at `saved_objects/stonehearth/building_templates` in your Stonehearth installation. Drop a JSON file or folder into the dialog, or paste a path and click **Scan**.

Find imported copies under **Custom**. They are saved in `saves/templates`. Deleting a copy leaves the original intact. For legacy designs, open and save them again in Stonehearth’s newer building designer. If a resource is missing, enable the corresponding mod for the Rust edition before importing.

When importing a blueprint, the game looks for nearby space on the same floor for furniture that overlaps the building and on the same wall for unsupported fixtures. Hover over **Skip items** to see any remaining conflicts and their coordinates in the template. Click to leave those items out of this placement. Click **Restore** or select the template again to include them.

## Town controls

- Select one of your hearthlings and click **Take control**. The default controls are WASD to move, Q and E to turn the camera, and Shift + W or Shift + S to climb ladders. Press Esc, select something else or switch windows to resume automatic work.
- Select the starting firepit or banner and click Move or press Shift + M. Moving the main banner relocates the town center and rally point. When placing a lamp, the gold highlight shows the area it can illuminate. The pointer label shows whether a worker can reach it.
- Choose **Lay grass** in the zones menu. Click or drag over bare soil at a single height. Green cells are eligible. You can cover up to 50 × 50 cells per selection at no material cost.
- Designate a finished building as barracks to station up to three idle soldiers indoors in peacetime. Select a soldier or party and click the town icon on the combat bar to return to the banner. Use a defend order to keep soldiers at a distant post.
- Use seed packets or eligible loose seeds in the field crop picker. With ACE, ten loose golden gourd seeds unlock the crop directly. You can also Shift-click loose seeds in town inventory or a container. Farmer level and field type requirements still apply.
- With ACE or another mod that provides native fungi, up to three wild mushrooms grow each morning on explored land 18–64 blocks from camp that gatherers can reach. Growth stops when nine are available nearby.
- Blacksmiths gain 8% smithing speed per level. Items in hand and in the hauling pack share a weight limit. Check the Attributes tab for the bonus and the Equipment tab for the backpack and current load.
- Click a missing craftable item in a delivery quest to open the workshop beside the checklist. Drag the checklist by its title bar or click another item to switch recipes.
- Select a loose item and click the loot icon with a red cross in the lower-left panel to cancel hauling for that item. Click the loot icon again or select it with **Loot Items** to resume.

## Graphics and frame rate

Windows defaults to Vulkan. Choose **Stonehearth Rust Playtest (DirectX 12)** in the Start menu to launch with DirectX 12. You can also run `.\StonehearthRustRe.exe --dx12` or `.\StonehearthRustRe.exe --vulkan` in PowerShell from the game folder. These flags apply only to the current launch.

Save your preferred graphics API under **Settings → Graphics** and restart the game. The frame limit defaults to 120 FPS. Changes take effect when applied. **Uncapped** keeps VSync enabled.

Hover over the bar above the speed controls to see timings for each stage. Press F11 to open the current log and look for `[gpu]` to see the graphics API, adapter, driver information, and frame acquisition, submission and presentation times.

## Game News

Release notes for your version can appear when you reach the main menu. Open Game News from the main menu or the in-game Esc menu to read recent updates and live notices that are still active. Reading pauses a solo game. Multiplayer sessions continue running.

By default, the game requests news from the feedback service using only the game version and notice IDs. Clear “Receive game news” in the news window to turn this off. Saved release notes and reading history stay in your local user folder, separate from your saves. You can read cached updates offline.

## Reporting a problem

Choose **Feedback** on the main menu or click the scroll icon below the date in the upper right of the town screen. You can also open the feedback center from the Esc menu. During play, **F8** opens a draft and captures the game scene without the interface. The key is rebindable. Inspect or remove the screenshot before submitting.

Select a category and enter a description plus a QQ number or email address. After a successful submission, the game remembers your contact, category and related mod on this device. Choose **Forget** to clear these preferences. **My reports** shows the status and developer notes for the last 100 locally recorded report numbers.

When a developer marks your report **Needs info**, choose **Reply** on the main menu or click the scroll marked with an exclamation point in town. Select the original report and choose **Add details**. You can add text or files. Saves and logs stay private. After a successful submission, the same report returns to **Pending review**.

The game checks your locally recorded report numbers at startup and every five minutes. Private receipts stay on this device with the report numbers, even when you clear your preferences. Older reports require the original QQ number or email address the first time you add details.

- **Public immediately** — Your description, game version, scene screenshot and media in the left column. Check these for private information. Each public PNG, JPEG or WebP can be up to 15 MiB. Each public MP4 or WebM can be up to 100 MiB.
- **Private files** — Choose any file type or drag files into the right column. Only developers can access these files, including template JSON, archives and private videos or images. The two columns share a limit of 12 manually added files including the scene screenshot. All attachments including diagnostics must fit within 200 MiB.
- **Developers only** — Your contact, system details, active mod versions and filtered log tail (up to 96 KiB). For crashes, select the previous session log. You can include one local save. Solo players and hosts can instead snapshot the world at submission time without overwriting saves. The scene may have changed since the screenshot.
- The latest completed stress test and the latest exported profile with its matching timeline are separate options. Videos, private files, saves and diagnostic files expire 30 days after resolution or rejection. Text, public pictures, status and notes remain public.

The game trusts the feedback service’s dedicated certificate without changing system trust. The [public website](https://110.42.63.59:18443/) requires separate browser trust. The certificate is at `ModSDK/source/crates/sh_client/assets/feedback-ca.crt` under the installation directory. Its SHA-256 fingerprint is `93ED32C176541F5D3B9EC7626EF697371175CEA1AB013348137E73E0BAA293E7`. If you cannot verify it, use the in-game board. If submission is interrupted, retry the same draft or export a diagnostic ZIP to `logs/feedback` to share privately with developers.

## Optional mods

Setup preserves installed mods. **If you have the six-mod bundle from 0.1.26 through 0.1.28, extract only `mods\sh_orbital` from this bundle into the playtest’s `mods` folder.** Move any previous copy of `sh_orbital` outside `mods` first.

1. Close the game and server. If updating, move the old folders for the mods you are replacing outside the playtest's `mods` folder. The folder names are `stonehearth_ace`, `extra_map_options`, `swamp_goblins`, `reedfolk`, `prepare_carefully`, `windroost` and `sh_orbital`.
2. Extract the mod bundle **directly into the folder containing `StonehearthRustRe.exe`**. The ZIP includes the `mods` folder. Check that you have `mods\stonehearth_ace\manifest.json` and `mods\stonehearth_ace\bin\stonehearth_ace.dll`.
3. Open **Mod Manager**, rescan and enable the mods you want. Keep the core packages first, followed by **Dragon Rider → ACE → Extra Map Options → Firefly Clan → Reedfolk of Reedwick → Prepare Carefully → Orbital Support**. Skip any you don't use.
4. ACE, Extra Map Options and Firefly Clan are version **0.1.1** and run native code. Verify each source before trusting its DLL, including when replacing an existing mod. Reedfolk **0.3.1**, Prepare Carefully **0.1.0**, Dragon Rider **0.6.0** and Orbital Support **1.1.0** require no DLL. Save and reload the configuration, then restart the game and create a world. With Prepare Carefully enabled, edit looks, attributes and traits on the roster and choose items and gold on the loadout page.
5. Use Dragon Rider 0.6.0 with the client and server in this build. Press F6, face open ground and press Q for Tideshear or Shift + Q for Emberhorn. Press E to mount Emberhorn. Press R to switch between flame breath and fireballs, then use the left mouse button to attack. Both attacks can destroy terrain and blocks in your own finished buildings. Start a new Windroost Isles map when upgrading from a version older than 0.4.0. See `mods\windroost\README.md` for controls.
6. Enable **Orbital Support (轨道战备 · 高空舰队)** (`sh_orbital`). After placing your camp, press **F6** and stay on foot. Hold left Ctrl, press **D D W** in sequence, then release Ctrl. Aim at open ground far from your town. Hold the left mouse button and release it to throw the beacon. **Precision strikes can hurt your own hearthlings and damage buildings.** Use **D S S W W S S W W** for a harmless confetti salute. All 13 codes are in `mods\sh_orbital\使用说明.md`.

## Multiplayer

Use the same 0.1.31 build, mod bundle and load order on every computer, including dedicated servers. This build uses network protocol 52 and mod API level 14. Configure DLL trust on each computer. For a dedicated server, save the configuration in the client first, close it, then run `sh_server.exe --language en`.

Client-hosted rooms support 2 to 16 players including the host. A dedicated server has no configured online limit by default (`--max-players 0`). Use `--max-players 16` to allow up to 16 players online. Each world has 255 player town IDs in addition to the server town. Offline towns keep their IDs. Reconnect with your original name to return to your town.

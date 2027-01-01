# StonehearthRustRe

[![Windows ModSDK](https://github.com/chezhou9413/StonehearthRustRe/actions/workflows/check.yml/badge.svg)](https://github.com/chezhou9413/StonehearthRustRe/actions/workflows/check.yml) [![License MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

An unofficial Rust reimplementation of Stonehearth for Windows x64. Players can build settlements, change Hearthlings' jobs, manage production, lead troops in battle, and run towns online with other players. The project is still in development, and its gameplay and saves differ from the original game.

**Compiling the game requires access to the private IronVoxel engine. Running either the client or the dedicated server requires a legitimate local installation of Stonehearth.** The engine source code is not needed to use the playtest or the standalone ModSDK. The core mods include the gameplay definitions. Your local installation provides the art, audio, language files, and building templates. This project is not affiliated with the developers or publishers of the original game.

An unofficial Rust reimplementation for Windows x64. Building the game requires access to the private IronVoxel repository. Playing or hosting requires your own Stonehearth installation. Choose English during setup or open **Settings → System → Language** in the game.

**[Download the playtest](https://github.com/chezhou9413/StonehearthRustRe/releases/latest)** · [English installation guide](docs/Install-en.md) · [Build and run](#build-and-run) · [Help with translations](locales/README-en.md)

Original Chinese document: [README.md](README.md)

## Join the playtest

**[Download the latest installer](https://github.com/chezhou9413/StonehearthRustRe/releases/latest)** · [Installation guide and optional mods](docs/Install-en.md) · [How to send feedback and view public reports](docs/Install-en.md#reporting-a-problem)

Run the Windows x64 installer whose name ends in `win64-Setup.exe` to try the playtest. The optional seven-mod bundle includes the ACE community expansion, Extra Map Options, Firefly Clan, Reedfolk of Reedwick, [Prepare Carefully](mods/prepare_carefully/README-en.md), Dragon Rider (including the Windroost Isles), and Orbital Support (轨道战备 · 高空舰队). The archive already contains a `mods` folder. Extract it directly into the directory containing `StonehearthRustRe.exe`, then enable the mods you want in Mod Manager.

1. Make sure you have Windows x64 and a local installation of Stonehearth, then run the playtest installer. In the wizard, first select the original game directory containing `mods/stonehearth.smod`, then select a separate installation directory for the playtest.
2. Open "Stonehearth Rust Playtest" from the Start menu and create a new town. For multiplayer, everyone must use the same installer and check that their mods and load order match.
3. Press **F8** in game to attach a screenshot of the scene without the UI. You can also send feedback from the main menu and the Esc menu. Enter a description and your QQ number or email address, check the images and videos, and submit. Check the status and developer notes under "My reports". See the [feedback guide](docs/Install-en.md#reporting-a-problem) for details on what is made public and what is kept as private diagnostic material.

### Playtest 0.1.30 · Bulk storage and transplanting, workshop assignments, and inventory favorites

[Windows x64 installer](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.30/StonehearthRustRe-0.1.30-win64-Setup.exe) · [Seven-mod bundle](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.30/StonehearthRustRe-0.1.30-7Mods-DragonRider-Orbital-win64.zip)

- In Place mode, select furniture on the same floor with a selection box to return it to storage. You can also press **Shift+U** when no item is selected. Use "Harvest & Mine → Uproot plants in an area" to move entire plants back to storage.
- Press **V** while placing a template to hide the roof or show only the ground floor. When construction starts, available furniture is used first according to quality. Construction into mountains excavates layer by layer from the top down.
- Workshop recipes that can be crafted immediately are marked with a green check. Click the crafter portrait next to a category to assign work, and right-click an ingredient slot to choose a preferred material.
- Drag the bottom-right corner of the town window to resize it, and click the star on an inventory item to favorite it. The Hearthlings window now includes a golem roster, and golems are no longer counted in the bottom bar's population count.
- Fixed carpets blocking paths, inability to sow flooded rice fields, and problems with feeding animals in barns and refueling workbenches with wood. Fixed crashes caused by UI textures running out of resources and by golem animation timing.
- When a report is marked "Needs info", you can add details and attachments from "My reports". After submission, the original report automatically returns to "Pending review".

**The multiplayer protocol has been upgraded to 52. Update the host, clients, and dedicated server together.** The seven-mod bundle is the same as in 0.1.29, so players who already have it only need to update the game. Back up the entire `saves` folder before upgrading. The save format is still 15. Towns created in 0.1.28 may have misaligned terrain.

### Playtest 0.1.29 · Restored original terrain generation and added the Orbital Support mod

[Windows x64 installer](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.29/StonehearthRustRe-0.1.29-win64-Setup.exe) · [Seven-mod bundle](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.29/StonehearthRustRe-0.1.29-7Mods-DragonRider-Orbital-win64.zip)

- Restored the terrain generation rules from 0.1.27. Hills and mountains retain their natural rock ledges, and slopes are no longer cut into a series of steps at equal heights.
- Added "Orbital Support (轨道战备 · 高空舰队)" 1.1.0 to the seven-mod bundle. Players who already have the six-mod bundle from 0.1.26 to 0.1.28 only need to extract `mods/sh_orbital` from the new bundle into the playtest's `mods` directory, then rescan and enable it in Mod Manager. This mod does not require a DLL.
- Once enabled, press F6 to enter walking mode. While walking, hold left Ctrl and press D, D, W in sequence, release left Ctrl, then press and release the left mouse button to throw the beacon. **Precision strikes will harm your own Hearthlings and buildings.** See `mods/sh_orbital/使用说明.md` for all 13 commands.

**Back up the entire `saves` folder before upgrading.** The save format is still 15, but terrain and buildings in towns created in 0.1.28 may be misaligned when loaded in the new version. We recommend starting a new town or continuing your existing town in [0.1.28](https://github.com/chezhou9413/StonehearthRustRe/releases/tag/v0.1.28). The multiplayer protocol has been upgraded to 51. Update the host, clients, and dedicated server together.

### Playtest 0.1.28 · Manual Hearthling control, town building, and game announcements

[Windows x64 installer](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.28/StonehearthRustRe-0.1.28-win64-Setup.exe) · [Six-mod bundle](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.28/StonehearthRustRe-0.1.28-Mods-Plus-DragonRider-win64.zip)

Back up `saves` before upgrading. The save format is still 15. **The multiplayer protocol has been upgraded to 50. Update the host, clients, and dedicated server together.** Players who installed the six-mod bundle for 0.1.26 or 0.1.27 do not need to download it again.

- Select a Hearthling and click "Control Hearthling manually". Move with WASD and rotate the view with Q and E. Press Esc to return to automatic work assignments. Select the starting campfire or the main banner and press Shift + M to move it.
- Use a selection box under "Areas" to lay grass over bare soil. Preview the lighting range and whether workers can reach the location before placing a lamp. Corrected the orientation of some furniture, improved hillside transitions, and reduced the rendering cost of Hearthlings off screen.
- Click a missing crafted item in a delivery list to show the workshop and the list side by side. Drag the list's title bar or click the next entry directly to keep viewing recipes.
- Click the loot button with a red cross in the ground item panel to cancel hauling for that item. Use "Loot Items" to resume when needed. Normal hauling is based on weight, and each Blacksmith level increases forging speed by 8%.
- You can now designate barracks and recall squads on expeditions. After farmers put down a full basket, they prioritize continuing to harvest. Eligible scattered seeds can unlock crops directly. With ACE enabled, wild mushrooms near the camp replenish daily.
- Fixed a crash caused by golems incorrectly accepting gift box tasks, and repeated click sounds in the template import screen. When importing a template, unsupported wall-mounted items now search along the wall for a suitable position.
- Added "Game Announcements" to the main menu and Esc menu, where you can review updates or turn off online announcements. Newly saved towns can be searched by map seed. Click a seed to copy it.

### Playtest 0.1.27 · Cooperative mining, template placement, and Mod API 14

[Windows x64 installer](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.27/StonehearthRustRe-0.1.27-win64-Setup.exe) · [Six-mod bundle](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.27/StonehearthRustRe-0.1.27-Mods-Plus-DragonRider-win64.zip)

Back up `saves` before upgrading. The save format is still 15 and the multiplayer protocol is still 47. Update the host, clients, and dedicated server together. **Players who installed the six-mod bundle for 0.1.26 do not need to download it again.**

- Removed the previous limit of 4 miners per mining area. Miners can dig at different locations at the same time, and will try to build temporary ladders if they cannot find a place to dig.
- When importing a building template, floor furniture that does not fit will look for an empty space on the same floor. Hover over "Skip conflicts" to see the remaining conflicts; click it to skip those pieces of furniture for this placement only.
- Workshops can switch directly to the recipe page of another assigned crafter. Corrected the orientation of workstations such as anvils and forges and the position of iron doors. Fixed loading failures for some ACE and Firefly Clan effects.
- Reduced redundant calculations for farm work assignments and storage placement, and simplified the rendering of distant trees, farmland, and Hearthlings.
- The feedback center lets you drag templates, archives, or videos into the right-hand panel for the developer only. Images and videos in the left-hand panel are still public.
- [Mod API 14](ModSDK/API14-en.md) supports callbacks on simulation steps and queries for terrain and riding routes. Mods can set animation sampling rates and the number of projectiles per volley for ranged weapons.

### Playtest 0.1.26 · Feedback center, workshop queues, and Mod API 13

[Windows x64 installer](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.26/StonehearthRustRe-0.1.26-win64-Setup.exe) · [Six-mod bundle](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.26/StonehearthRustRe-0.1.26-Mods-Plus-DragonRider-win64.zip)

**Back up `saves` before upgrading. You need to start a new town after upgrading.** This version uses save format 15. Continue playing old towns with their original version and matching mods. The multiplayer protocol is 47. Update the host, clients, and dedicated server together. If you use the six-mod bundle, switch to the 0.1.26 version.

- Click the scroll below the town date to open the feedback center, or press **F8** to attach a screenshot without the UI. Public reports and "My reports" can be filtered by category and status. Details, attachments, and developer notes appear on the right. The game version is shown in the bottom-left corner.
- Workshops now sort and pause "Craft directly" and "Maintain stock" separately. Crafters prioritize direct crafting orders and finish their current batch when a queue is paused.
- Prepare Carefully can save and apply attribute presets for the whole party. Furniture placement distinguishes between stored items and newly crafted items. Miners retain their digging progress when someone blocks their path.
- [Mod API 13](ModSDK/API13-en.md) supports combat pets, projectiles, layered terrain, and world subtitles, and provides an offline data workbench and sample mods. The six-mod bundle updates five Reedfolk guard definitions.

### Playtest 0.1.25 · Workshop assignments, pasture bedding, and town trials

[Windows x64 installer](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.25/StonehearthRustRe-0.1.25-win64-Setup.exe) · [Six-mod bundle](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.25/StonehearthRustRe-0.1.25-Mods-Plus-DragonRider-win64.zip)

The multiplayer protocol has been updated to 45. Update the host, clients, and dedicated server together, and keep mods and load order the same. Players who installed the six-mod bundle for 0.1.22 can keep using it.

- This update reduces redundant calculations for work assignments and pathfinding in large towns, and optimizes Hearthling routes and shadow rendering. The bottom bar is now ordered as multiplayer, announcements, and trade quests. Quest buttons now use the original vertical icons, and spacing on narrow screens has been adjusted.
- In a workshop, use "Assignments and materials" to specify which categories of orders each crafter accepts and to choose preferred materials for recipes. If the preferred material runs short, other available materials are used to make up the difference.
- Hearthlings can reserve a job change even if their prerequisite job level is too low. The token is not consumed while waiting. The job changes automatically once the level requirement is met and the token is available. Press `K` to open the furniture inventory directly.
- Fixed Brewers in ACE being unable to enter treading vats. Herders prioritize suitable bedding when bringing animals back to their pens, and livestock find beds on their own at night or in bad weather.
- The Trial of the Glorious Hearth checks the town's total supply of thick bandages and minor healing potions, counting finished products in medicine cabinets, workshop storage, and in transit. Click a medical item whose target has been met to view its inventory.
- Improved how miners evacuate before digging away steps. Fixed temporary passages disappearing too early when changing construction after pausing it. Weapon hits can cause effects such as bleeding, hamstringing, and low morale.

### Playtest 0.1.24 · Scheduled job changes, farms, and patrols

For multiplayer, update the host, clients, and dedicated server together, and keep mods and load order the same. You can continue using the 0.1.22 mod bundle.

- After choosing a job, if the token is missing you can click "Reserve this job change". The Hearthling automatically collects the token when it arrives, and the reservation can be canceled while waiting. Click a missing-material notification to locate the crafter. Hover over equipment to view damage, defense, and range.
- Use Shift + L to select an area and haul loose items. Natural drops more than 64 blocks from camp must be designated manually. Hearthlings only look for seats within 28 blocks when eating.
- Fields can be filtered by crop use, and six field types can be selected directly with ACE enabled. When choosing seeds, you can see suitable seasons, irrigation, expected yield, and time to maturity. Outdoor sowing stops in winter, but sowing under shelters and underground is still possible. Hunting areas are divided into three levels by tree density, which affects trapping speed.
- Improved patrols that kept starting and stopping. Select an enemy and click a squad button, or press Shift + 7, 8, 9, or 0 to order the red, blue, green, or purple squad to attack. Alerts are cleared automatically once the attacking group is eliminated.
- On Hard difficulty, when a level 1 town has no more than 10 Hearthlings, normal raiding monsters have 20% less health and deal 15% less damage. In the Copper Dragon Egg event, the town gate holds for a full 28 game hours, and you can still protect the Dragon King and the dragon egg after the gate falls.
- Fixed being unable to confirm expansion after changing a road's color. Improved camera movement in narrow mine tunnels. Pending mine tunnels are visible while building ladders, and other areas can be viewed while marking an area.

### Playtest 0.1.23 · Rescue, pastures, and large-town performance

The multiplayer protocol is 44. Update the host, clients, and dedicated server together, and keep mods and load order the same. Players who installed the mod bundle for 0.1.22 can keep using it.

- Downed Hearthlings immediately call for help, and nearby companions can put down their work to rescue them. Select an injured Hearthling and click the rescue icon to assign a rescuer. If no bed is available, rescuers first place the injured Hearthling on dry open ground. Equipment is retained after recovery.
- Hungry livestock in pastures eat suitable feed placed on the ground in the same pen. Herders can also use ACE's generic fodder and species-specific giant crop feed.
- Market merchants mostly face the aisle while open, and only occasionally turn to greet Hearthlings who stop in front of them. Merchants keep facing the same direction when people walk past.
- Natural raids unlock gradually based on the town's progress and the number of days since starting. There is a recovery period between raids, and roaming stone creatures gain health as your military strength grows. Miners try to evacuate when attacked.
- Reduced redundant calculations when finding dining seats, assigning hauling, and scheduling construction in large towns. Improved river-crossing routes, water inflow into channels, and close-up viewing of mine tunnels.
- Tap Space to pause or resume at the previous speed. Shift + left-click inserts a priority work order or moves an existing order to the front of the queue. Ctrl + left-click pauses or resumes a work order.
- "Trade and quests" is separate from normal notifications, and notifications can be filtered by category and cleared. Added information about field water levels, light, container capacity, unlocked plants, and missing fuel.

### Playtest 0.1.22 · Building, storage, and ACE farming

**If 0.1.22 fails to load at 63%, download the installer again and choose "Repair same version", or use the updated portable version.** The 0.1.22 mod bundle does not need to be downloaded again.

**Upgrading to save format 14 from 0.1.21 or earlier requires a new town.** Back up `saves` first. To continue playing format 13 towns, keep the old game version and its matching mods. If you use an older version of ACE, update to this version's bundle separately. The multiplayer protocol is 42. Update the host, clients, and dedicated server together, and use the same mods and load order.

- Without ACE, the Firefly Clan's "Firefly Market" recipes correctly recognize "Potted Timothy", and the starting cart and pet food bowls load normally. Fixed fish and pet food failing to load with ACE enabled because the Hearthling meal-sharing animation was missing.
- Corrected roof heights, support checks for combined furniture, and the orientation of some workbenches. Workers prioritize placing blocks they can build within reach. Selecting Hearthlings and items under tree canopies is easier.
- When Trappers collect traps, trapping rewards and prey drops are calculated separately, and both may still be empty. Extra yield skills only increase the former. Tamed prey become pets.
- ACE makes starting crops available by kingdom and unlocks designs according to the town's promotion path. Fixed planter-specific seeds failing to unlock plants, some potted plants being misaligned, and missing harvest rewards.
- Stockpiles, crates, cabinets, and workshop supply boxes accept items according to their own filters. Fixed pets being unable to eat specialized feed and Herders being unable to return to the pasture after collecting feed.
- Corrected recipe gold costs and accounting, improved Archers' positioning during training, and reduced cases of automatic targeting interrupting healing actions.
- Hosts can set a population limit for each town. When a direct connection is refused, the game prompts you to check the port and room status.
- Continuous redrawing pauses when the single-player Esc menu is idle. In-game feedback supports manual Windows proxies. If the connection times out, you can copy a public summary without logs and open GitHub to submit it manually.

### Playtest 0.1.21 · In-game feedback, story, multiplayer, and building

- Amberstone Clan rabbits now display localized names when joining a town. Rabbit names that still show translation keys are corrected when a save is loaded.
- With ACE enabled, accepting the Old Khan's challenge unlocks the scouting gong. Towns already waiting for this gong receive the recipe after loading. It is crafted by a level 4 Blacksmith using an advanced anvil, and the quest window indicates the required workstation.
- You can submit problems or suggestions directly from the main menu and Esc menu without a GitHub account. After submitting, you can copy the report number or check its progress.
- If the previous session recorded an error, the game asks whether you want to report it on restart. Before submitting, you can preview the summary, choose whether to include environment information and logs, or export a ZIP file.
- Fixed an incorrect downgrade warning when updating from 0.1.19.
- Sites such as undead cemeteries and goblin camps check the entire area of ground and the standing positions of their occupants, preventing camps from spanning two levels or sinking into ditches.
- Goblin tribute letters now explain the deadline and the consequences of delivering or refusing. The list can be reopened after closing it, and the town's available supplies are checked again upon delivery.
- In multiplayer, private quests are answered by the town that receives them, and each player can turn off combat alerts separately. Timers for returning caravans and some story events pause while the player is offline.
- Corrected the orientation of workbenches, tables, cabinets, and crates. Reduced grid brightness when building, placing, and mining. Distances on both sides are shown when splitting a wall, and presets whose construction has not started are hidden after leaving the designer.
- Newly drawn or stretched blocks of the same type can merge with adjacent structures. Hearthlings' strides change with the actual distance moved, reducing sliding.
- Town inventory excludes uncollected supplies in the wild, ruin decorations, and unopened treasure chests. Workshops can locate mature crops, wild resources, and planters with selected seeds. Picking fruit and felling fruit trees are calculated separately.

### Playtest 0.1.19 · Large-town multiplayer, combat, and crafting

**The version number is still 0.1.19, but the multiplayer protocol has been upgraded to 40.** If you still see protocol 39 under "About → Version", download the installer or portable version again. The host, clients, and dedicated server must be updated together. Format 13 saves and the installed 0.1.19 mod bundle can still be used.

- Map data for large towns is transferred in chunks, fixing errors about network frames exceeding the safety limit when joining a room. Reduced redundant transfers of buildings, work orders, plants, and town logs.
- When Hearthlings and enemies attack after chasing a target, animations, projectiles, and hit effects are synchronized. Distance and obstructions are checked again when a melee attack lands.
- Fixed materials being shown as missing when they were available. The crafting panel distinguishes between collected or reserved materials, materials awaiting storage, and materials that cannot currently be collected.

#### Hunting, crafting, and building

- Select a Northern Alliance Archer and right-click a huntable animal to hunt it without marking an area. Select the animal to see who is hunting it or why the hunter cannot set out.
- ACE trapping zones offer more prey choices based on local species. Bones can be obtained from collecting traps, slaughtering livestock, and defeating some monsters. Weavers' spindles can use any bone.
- Added generic material names and icons to ACE recipes, and fixed items such as ordinary cloth rolls, feathers, grain, flour, poultry, and herbs being unusable in their corresponding recipes.
- Fixed animals repeatedly disappearing at the edge of the view, and terrain cutaway views being blank or not showing old tunnels.
- Workers continue excavating the nearby roadbed when building roads. Fixed crafters repeatedly collecting materials without producing anything, and improved river-crossing routes when bridges are present.
- Added the Carpenter's pet bed recipe, and corrected the orientation of the Herbalist's workbench and the position of plants in herbal containers. Furniture can be placed on carpets, and grass harvested from ACE fields can be used to make beds.
- Fixed missing endemic plants in Firefly Clan swamps and Beastmasters walking in place during combat.

### Playtest 0.1.18 · Installation updates and ACE dragon combat animations

**If your upgrade was blocked or ACE dragons split apart during combat, download the installer or portable version from this page again.** This fix still uses multiplayer protocol 38. For multiplayer, update the host, clients, and dedicated server together. Existing Dragon Rider 0.6.0 and Prepare Carefully 0.1.0 can still be used.

- Fixed the installer misidentifying original game asset packs stored separately. When an upgrade encounters a directory conflict, it now shows the reason and both directory locations in advance.
- Fixed ACE copper, fire, ice, and nature dragons incorrectly using juvenile skeletons at the mature and adult stages. Combat idle, chase, and claw attacks use the corresponding dragon animations.
- Workers no longer automatically go to enemy camps to haul wood. Use "Loot Items" (default Shift + L) to select camp supplies and stolen goods with a selection box; some items can also be selected individually. Goods remain where they are after an enemy stockpile is destroyed.
- Fixed some very hungry Hearthlings remaining idle. Hearthlings whose position is blocked by furniture or plants now look for a way out first. Select a Hearthling to see why they are waiting to eat.
- Building templates, placed models, and placement boxes now share the furniture's actual dimensions and rotation origin, correcting offsets and overlapping grid cells for tables, chairs, shelves, and other fixtures. Selecting travelers, merchants, golems, and plants now shows their corresponding appearance.
- Under "Settings → Graphics", the UI can be scaled from 60% to 200%. Adjusted the multiplayer lobby layout and reduced camera drift during manual control and flickering when entering a map.
- The starting population follows the roster. [Prepare Carefully](mods/prepare_carefully/README-en.md) lets you adjust starting supplies, gold, Hearthling appearances, attributes, and traits. Returning to a previous job restores that job's level and remaining experience.
- With ACE enabled, select a stone oven, kiln, or forge to choose which fuels can be added. Stone ovens use firewood by default. Click "Restore Defaults" to restore each appliance's own settings.
- With [Dragon Rider](ModSDK/examples/windroost/README-en.md) enabled, press F6 to walk, face open flat ground, and press Shift + Q to call the Emberhorn Dragon, then press E to mount it. Press R to switch between cone-shaped fire breath and fireballs, and left-click to attack. Both attacks can set enemies on fire and destroy terrain and your own completed buildings.

When moving furniture a long distance, workers deliver it using ladders and passages between floors. Use the harvesting tool to select placed piles of wood, stone, clay, or wheat bundles, and workers will break them down into raw materials in batches. Shelves and baskets display the items actually stored in them.

Selecting an animal now shows its model in the bottom-left corner. Fixed Northern Alliance winter worker outfits missing coats and hairstyles, and fruit trees turning into giant logs after harvesting.

After canceling a project or demolishing an entire building, ground dug up by workers is refilled with its original material. Soil and stone excavated for foundations are kept for backfilling; normal mining still drops resources.

**Back up your saves before upgrading, and start a new town after upgrading.** This version uses save format 13, and the mod API level remains 11. Continue playing format 12 towns with the corresponding older version.

### Playtest 0.1.17 · Furniture placement, layered harvesting, and pathfinding

When placing furniture, drag with the left mouse button to place a row, and drag with the right mouse button to rotate the camera. Right-click pending furniture to cancel its order, or right-click empty ground to exit. Fixed overlapping footprint grids and the orientation of some shelves, wooden workbenches, and Engineer workbenches. Length, width, and height are shown when adjusting rooms. Click a dividing pillar between walls of equal height again to merge the wall sections.

Area harvesting only selects resources on the same terrain layer as the starting point. The town inventory limit can be adjusted or removed under "Settings → Gameplay". When a storage area is set not to accept items, items that have not yet been moved still count toward inventory.

The save list can display town screenshots. Pets prefer pet beds and pathfind according to the actual floor when following their owner. Fixed squad members getting stuck after receiving a new order at the top of a ladder, difficulty selecting Hearthlings in water, and missing celebrations when a town is promoted.

**The multiplayer protocol has been upgraded to 34.** Update clients and dedicated servers together to 0.1.17. The save format is still 12, and the mod API level remains 11. See the [project guide](docs/IronVoxel-Projects-en.md) for instructions on the deep well map.

### Playtest 0.1.16 · Original template import, turret fixtures, and farm assignments

The second build still shows 0.1.16. Open "Design & Build → Building Templates → Import from original", select player templates, and they become available under "Custom". You can drag in JSON files or folders directly. Copies are saved in `saves/templates`, and the original templates remain unchanged.

The Windows installer and portable version include [Chinese Translation](https://steamcommunity.com/sharedfiles/filedetails/?id=1359505430) by law. The game only loads the Simplified Chinese language file. When packaging the game yourself, `scripts/package.ps1` reads the subscribed Chinese translation pack from the Steam library pointed to by `STONEHEARTH_STEAM_DIR` or `asset_paths.json`.

Construction crews in the turret and inn stress tests can take over installing doors, windows, and furniture. After updating, click "Retest" so the construction crew starts with the new division of work. When a turret is selected, its name is displayed in the current language.

Farmers choose jobs based on actual distance between field tiles, preferring to till and sow their current tile and adjacent tiles consecutively. Nearby farmers can take over while distant farmers are still on their way. Tasks whose farmer is about to arrive or has already started remain assigned to that farmer.

### Playtest 0.1.15 · Terrain preloading and building experience

When the camera rotates, the ground, water surfaces, and excavation cutaways around the focal point are prepared in advance, with terrain in the center of the screen displayed first. Adjusted seasonal changes for trees, road previews, and indoor lighting. Windows players can choose Vulkan or DirectX 12 under "Settings → Graphics"; the change takes effect after restarting the game.

The placement menu supports continuous input and multiple search keywords. After leaving the search box, you can move the camera with WASD or rotate furniture with shortcuts. With a movable plant or container selected, the default shortcuts are Shift+M to move it and Shift+U to store it. Single-player players and multiplayer hosts can raise the population limit of each town to 1000 under "Settings → Gameplay".

In Dragon Rider multiplayer, observers see continuous flight, turning, and wing-flapping animations. Riders, nameplates, and water splashes follow the same pose.

**Back up your saves before upgrading.** This version uses IronVoxel 1.0.0-rc.1, save format 12, multiplayer protocol 33, and mod API level 11. When transferring a town, copy both the `.shsave` file and the `.regions` directory with the same name. Existing format 11 towns must be opened with the corresponding older version. All multiplayer participants should check the protocol and mods under "About → Version".

Expeditions are scheduled independently by the engine. Mod scenes can take over the entire screen; use the back key to view the town again, while squad members remain on their original map. Open "Profiler" in the developer tools, start capturing, and select the IronVoxel tab to view terrain memory, video memory, GPU rendering time, pathfinding, and the number of Hearthlings on expeditions.

### Playtest 0.1.14 · House remodeling and row placement

Select a completed house whose design has been preserved and click "Remodel" to make openings, change walls, or add blocks. You can see how many blocks will be removed and added before confirming.

When placing furniture, drag with the left mouse button to place a row from your inventory, and drag with the right mouse button to rotate the camera. Right-click pending furniture to cancel that order, or right-click empty ground to exit. Click the search bar or press Ctrl+F to enter a search term. Press Esc to keep the filtered results and return to the map.

With ACE enabled, adjust options such as automatic crafting, quest-specific storage, harvesting, and farming under "Settings → ACE". This version fixes a crash that occurred when moving the mouse onto the map after selecting the foraging tool.

### Playtest 0.1.13 · Town compendium and linked storage chests

Press Esc and open the town compendium from the game menu, or use the default shortcut J. Click links in an entry to view related materials and recipes, then return to the previous page. Normal storage chests can be linked in bulk, synchronize filters, and show combined inventory. Shortcuts can be changed in Settings.

### Simplified Chinese, English, and mod translations

The installation wizard supports Simplified Chinese and English. Existing players can switch languages under "Settings → System → Language", and the dedicated server can use `sh_server.exe --language en` to display English logs.

Mods can include their own language files covering manifests, items, quests, and native DLL panels. To create a language pack, see the [translation guide](locales/README-en.md) and the [mod localization guide](ModSDK/Localization-en.md).

For multiplayer, the host, clients, and dedicated server must use the same release packages, mod files, and load order. See the [player installation guide](docs/Install-en.md) for steps to install and enable the mod bundle.

### Large-town performance optimizations

Hearthling work assignments, hauling, and pathfinding share calculation results, and construction and water simulation reuse records for unchanged areas. Night lighting is calculated by screen region.

Special thanks to Alviun for the [optimizations](https://steamcommunity.com/sharedfiles/filedetails/?id=3783969029) published in the Stonehearth mod [All Of the Compute (AOC)](https://github.com/Alviun/all-of-the-compute), especially the ideas for reducing repeated pathfinding, storage filtering, and water calculations. These optimizations are built into the playtest, so you do not need to install AOC separately.

### Update an installed playtest

Close the client and dedicated server, then run the new installer directly. The wizard shows the version installed for the current Windows user, the installer version, and the location that will be updated. Check the path and choose "Update". You do not need to uninstall first. If the version numbers are the same, you can choose "Repair same version". If the installer is an older version, you will be asked separately to confirm the downgrade.

Updates replace the program, core gameplay, and Mod SDK, while preserving saves, personal settings, player mods, and trust settings. Back up important saves before updating. "About → Version" in the main menu lists the current save format, multiplayer protocol, mod API level, and core mod versions to help diagnose compatibility problems.

## Build from source

You need Git, PowerShell 7, and a stable Windows x64 Rust toolchain that supports Rust 2024. If you use the MSVC toolchain, install the "Desktop development with C++" workload from Visual Studio Build Tools and the Windows SDK. Clone both repositories into the same parent directory, preserving the capitalization of `IronVoxel`. Original game assets are not needed for compilation.

```powershell
git clone https://github.com/chezhou9413/StonehearthRustRe.git
git clone https://github.com/chezhou9413/IronVoxel.git
Set-Location StonehearthRustRe
pwsh -File .\scripts\build.ps1
```

The [build script](scripts/build.ps1) uses each project's lock file to compile, in order, IronVoxel and its editor, the main game workspace, and the ModSDK. It places the client, server, core gameplay DLL, gunner example DLL, and source patch tool in their respective runtime directories. The build cache is located in `%LOCALAPPDATA%\StonehearthRustRe\target`. Close any programs using these files before rebuilding.

You can drag [StonehearthRustRe.ivproject](StonehearthRustRe.ivproject) into the IronVoxel editor to view and edit game source code, asset definitions, and mods, check the project, and export a release package for the current platform. See the [project guide](docs/IronVoxel-Projects-en.md) for packaging commands and platform dependencies.

If you are only developing native mods, run `cargo build --release --locked --workspace --manifest-path ModSDK/Cargo.toml` in the root of the game repository to build the API library and gunner example independently. See the [development guide](CONTRIBUTING-en.md) for the project layout, API maintenance, and installer creation.

### Specify the original game installation

If the main game pack is automatically detected in a common Steam library, you can start the game directly. If it is installed elsewhere, copy the [configuration example](asset_paths.example.json) to `asset_paths.json` and change `game_assets` to the game installation directory containing `mods/stonehearth.smod`. You can also pass `--game-assets` for a single launch. See [read-only resource mounting](docs/External-Resources-en.md) for details.

```powershell
.\StonehearthRustRe.exe
```

### Multiplayer

```powershell
.\sh_server.exe --port 27550 --difficulty normal
```

When creating a room in the client, you can choose 2 to 16 players, including the host. By default, the dedicated server does not limit concurrent online players. You can also explicitly select unlimited players with `--max-players 0`, or limit it to 16 human players with `--max-players 16`. System towns do not take up online slots. Each dedicated server world has 255 player town IDs. Offline towns retain their IDs, and reconnecting with the original name returns you to your town. Actual capacity depends on map space, machine performance, and network bandwidth.

When creating a room, the host can choose Peaceful, Normal, or Hard, and everyone uses the same difficulty. On the dedicated server, `--difficulty` corresponds to `peaceful`, `normal`, and `hard` respectively, and defaults to Normal. Existing towns opened for multiplayer retain that world's difficulty. If the host opens the menu while clients are online, the game continues; use the speed bar to pause.

In the client's "Multiplayer" menu, enter the domain name or IP address and the port separately, or paste `play.example.com:27550` or `127.0.0.1:27550` directly. Tunneling uses TCP; the joining player enters the public domain and public port provided by the tunneling service. All participants should use programs built from the same commit, the same original game assets, mod DLLs, and load order. If an old save cannot be loaded after an update, keep a backup and create a new map.

## Custom gameplay

The core gameplay is itself a [`sh_core`](assets/core/manifest.json) mod. It uses the same manifests, JSON definitions, data patches, and native DLL bindings as player extensions. Pathfinding, work assignments, production, and rendering are handled by Rust. Custom behavior can be added through events, commands, the UI API, or compile-time source patches.

The [gunner example](ModSDK/gunner/README-en.md) includes job progression, four firearms, Blacksmith recipes, animations, particles, sound effects, and a combat statistics panel. In the main menu's "Mod Manager", select "Create Gunner Example", check its source, and enable it. The generated copy is in `mods/gunner`, and updating the SDK will not overwrite it.

![Preview of the gunner example's clothing and four firearms](ModSDK/gunner/preview.png)

| What you want to do | Start here |
| --- | --- |
| Define items, recipes, and events | [Core data and mod rules](docs/Mod-Event-Rules-and-Scripts-en.md) |
| Write DLLs and interfaces | [ModSDK](ModSDK/README-en.md) · [C header file](ModSDK/include/sh_mod.h) · [UI API](ModSDK/UI-en.md) |
| Adjust jobs and combat behavior | [Job assignments](ModSDK/Automation-en.md) · [Step-by-step tasks](ModSDK/WorkSteps-en.md) · [Combat API](ModSDK/Combat-en.md) |
| Patch Rust functions | [Source patches and load order](ModSDK/SourcePatches-en.md) |
| Add or override translations | [Language pack guide](locales/README-en.md) |

Native DLLs and source patches can execute native code. Review their source first; see the [security policy](SECURITY-en.md) for details.

## Build and run

1. Install Git, PowerShell 7 and a stable Windows x64 Rust toolchain with a compatible linker. Clone `chezhou9413/StonehearthRustRe` and the private `chezhou9413/IronVoxel` into sibling directories. Run `pwsh -File .\scripts\build.ps1` from the game repository. The standalone ModSDK builds without IronVoxel.
2. If Steam discovery misses your installation, copy `asset_paths.example.json` to `asset_paths.json` and set `game_assets` to the folder containing `mods/stonehearth.smod`.
3. Run `.\StonehearthRustRe.exe` for the client or `.\sh_server.exe` for a dedicated server. Use matching builds, assets and enabled mods on all peers. Only load native mods you trust.

## Contributing and license

Please read the [contribution guide](CONTRIBUTING-en.md) and the [code of conduct](CODE_OF_CONDUCT-en.md). The project's original code, documentation, original definitions, and original example assets are licensed under MIT. The original Stonehearth JSON in the [core definition package](assets/core/definitions) is not covered by this project's MIT license. You can read the [Chinese reference translation](LICENSE.zh-CN.txt) and the [original English license](LICENSE). Retain the original copyright and license notices when distributing copies or substantial portions of the project.

The Stonehearth name, original code, and game assets belong to their respective rights holders. The project's MIT license does not grant the right to distribute original game assets. Third-party dependencies and external mods retain their own licenses. Under "About" in the main menu, you can view the Rust version's permissions, open-source notices, and the original game's third-party notices separately.

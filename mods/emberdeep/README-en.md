# Emberdeep 0.1.0

Original Chinese document: [README.md](README.md)

This is a standalone native mod with the namespace `emberdeep`. This package was built with IronVoxel 1.0.0-rc.1 and compiled with the API 13 SDK, retaining the existing cross-map squad API. The matching client and server use multiplayer protocol 47.

## Installation and enabling

1. Close the client and dedicated server. Place the `emberdeep` folder from the archive in the game's `mods` directory, and check that `mods/emberdeep/manifest.json` and `mods/emberdeep/bin/emberdeep.dll` exist.
2. Open "Mod Manager" from the main menu, rescan, and enable "Emberdeep Mine". DLLs run with the current user's permissions. Verify the source, then check "Trust this mod's native code", save, and apply. In multiplayer, the host, server, and all players must install the same version and each set up trust separately.
3. After making camp, open "Mod Panel" at the bottom right of the game screen and select "Emberdeep Mine". Commands submitted while paused are not processed until the simulation continues.

## Your first descent

Select three adult permanent Hearthlings who are able to act, and leave at least one permanent Hearthling to guard the town. Squad members keep their current equipment; work items they are holding stay in town. Bring one basket of collectible berries, turnips, carrots, pumpkins, or corn. The food is consumed on departure and converted into three rations.

The mine has one level. The entrance direction may change each time you set out. Use the dropdown at the top to select the whole squad or a single member. Move the mouse over a target to view its description.

| Operation | Result |
| --- | --- |
| Left-click the ground | Move along passable mine tunnels, up to three tiles at a time |
| Left-click a red patrol guard or the Golden-Horned Gatekeeper | Approach and attack. Lines of fire are blocked by rock walls and unmined veins |
| Left-click an orange or blue-gray vein | Approach and collect copper ore or iron ore. Mined-out veins become passable |
| Left-click the treasure chest | Defeat the gatekeeper to open the chest and obtain 80 gold and 6 iron ore |
| Use a ration | Restore half of the target's maximum health; can revive a downed companion. Whole-squad mode prioritizes the member with the lowest percentage of health |
| Right-drag, double right-click | Rotate the map or restore the initial angle |
| View the main town or use the back key | Temporarily leave the full-screen map. Reopen it to continue |
| Gather at the entrance | The whole squad moves toward the cyan entrance. Multiple orders are needed if it is far away |
| Return to town with loot | Once all members able to act reach the cyan evacuation area, bring back the whole squad and its gains. Ore is delivered to camp, gold is added, and experience goes to each member's current job |
| Emergency retreat | After confirming again, rescue the whole squad and forfeit this expedition's ore, gold, and experience. The squad is rescued automatically if everyone goes down |

Guards act once after each valid move, attack, mining action, chest opening, or ration use. The main town continues to simulate while the mine waits for commands, and squad members outside town do not work in town at the same time. Injuries carry back to the main town. Downed Hearthlings retain at least one health point after being rescued.

## Saving and removal

Save normally through the game. To back up, copy `.shsave` and the `.regions` directory with the same name (if present). After loading, reopen the mine from "Mod Panel". Squad members' health, mine tunnels, enemies, loot, and turns are saved with the town.

**Before disabling or removing the mod, bring every player's squad back to town and save again.** If loading reports that `emberdeep:run` is missing, restore this mod, make sure it is enabled and trusted, and then load the save again.

## Build from source

Place the source in the `mods/emberdeep` directory of the game development repository. This mod depends on the game repository's `ModSDK/sh_mod_api` and the private engine. Follow the [source build instructions](../../README-en.md#build-from-source) to place `IronVoxel` and the game repository in the same parent directory, then run the following command in the root of the game repository.

```powershell
$target = Join-Path $env:LOCALAPPDATA 'StonehearthRustRe\target'
$triple = rustc --print host-tuple
cargo build --release --locked --manifest-path .\mods\emberdeep\Cargo.toml --target $triple --target-dir $target
if ($LASTEXITCODE -ne 0) { throw '模组构建失败' }
New-Item -ItemType Directory -Force -Path .\mods\emberdeep\bin | Out-Null
Copy-Item -LiteralPath "$target\$triple\release\emberdeep.dll" -Destination .\mods\emberdeep\bin -Force
```

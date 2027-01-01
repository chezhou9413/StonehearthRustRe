# Copperwing Sentry · Gunner

Original Chinese document: [README.md](README.md)

The gunner is a ranged job example that uses a native DLL, including a job definition, blacksmith recipes, weapons, attack animations, a combat skill and a combat-record panel. Character and equipment preview images are in `ModSDK/gunner/preview.png`; in the game, hearthlings keep their own faces.

## Getting started

1. In the mod manager on the main menu, choose "Create Gunner Example". The manager copies the playable files to `mods/gunner`. If a folder with the same name already exists, the original files are kept.
2. After checking where it came from, tick "Trust this mod's native code" for "Copperwing Sentry · Gunner", then save and hot reload. In multiplayer, every end uses the same files and load order.
3. Create a new map and build a blacksmith's workbench. Have a level 1 blacksmith make a Copper Sparrow handgun under "Copperwing Firearms" using 2 copper ingots and 1 wood. Prepare a footman who has reached level 2, and choose gunner in the promotion tree.
4. Put the gunner in a squad. Firing needs no extra ammunition. Store upgrade weapons somewhere in this town that can be reached, and gunners of the right level will pick up a higher-level main-hand weapon on their own.
5. "Gunner · Shooting record" in the character details shows equipped stats, combat record and focus state. Automatic focus is on by default, and can be switched to manual.

## Blacksmith recipes

All four weapons use API 13 direct-fire projectiles and lead the target based on its direction of movement when fired. The table below lists base values; actual values are also affected by job progression and other mods.

| Weapon | Blacksmith level | Requirement | Materials | Base damage per round | Range | Weapon armor piercing |
| --- | --- | --- | --- | --- | --- | --- |
| Copper Sparrow Pistol | 1 | Change job from level 2 Footman | Copper ingot × 2, wood × 1 | 29 | 41 | 0% |
| Blue Jay Carbine | 2 | Level 2 Gunner | Iron ingot × 2, copper ingot × 1, wood × 1 | 37 | 49 | 10% |
| Echo Repeater | 4 | Level 3 Gunner | Iron ingot × 3, bronze ingot × 1, leather × 1 | 25 × 2 | 47 | 12% |
| Hawkeye Long Rifle | 5 | Level 5 Gunner | Steel ingot × 3, gold ingot × 1, wood × 1 | 66 | 60 | 32% |

The character panel also counts hearthling attributes and job progression. Armor, focus and the level-6 specialty take effect at their corresponding points in damage settlement. The two shots of the double-shot are rolled separately; after the first shot defeats the target, the second isn't fired into empty space.

## Job progression

| Level | Specialty | Effect |
| --- | --- | --- |
| 1 | Take Aim | Increases damage by 15% for 6 seconds; 18-second cooldown |
| 2 | Calibrated Sights | Range increased by 3 cells |
| 3 | Volley Drill | Weapon base damage increased by 10% |
| 4 | Armor-piercing Rounds | Ignores 10% of armor, then reduces the remaining armor by the weapon's armor-piercing ratio |
| 5 | High Ground Observation | Range increased by another 4 cells |
| 6 | One Decisive Shot | Damage increased by 25% when shooting enemies at or below 30% health |

## File index

- [Job](jobs/gunner.json) defines the prerequisite job, talisman, outfit and upgrade table. The [recipe index](data/recipes.json) merges the four recipes into the blacksmith's workshop.
- `stonehearth:combat:weapon_data` in the [double-shot main hand](entities/echo/weapon.json) controls damage, range, projectile speed and muzzle position. `sh_core:ranged_attack` binds the animation, firing frames, armor piercing, projectile, and firing and impact effects.
- The [double-shot animation](entities/echo/fire.json) runs at 30 frames per second, and the first frame also serves as the ready pose. The two shots are on frames 11 and 19. Sound timing in the [firing track](entities/echo/shot.json) uses milliseconds, and muzzle particles trigger on the actual shot-leaving event.
- The [projectile](entities/round.json) uses its own model and tracer, and triggers [sparks and dust](effects/impact.json) on impact. The held model is made around the local origin of `mainHand`; inventory and ground display use a separate `iconic.qb`.
- [Combat skills](data/combat.json) and [hearthling components](data/components.json) provide statuses and persistent data. The [DLL binding table](data/native.json) corresponds to `gunner/src/lib.rs` in the SDK. The copy generated inside the game only carries the DLL needed to run.

## Rebuilding

Run the following command from the game root folder. Building needs a Windows x64 toolchain that supports Rust 2024.

```powershell
cargo build --release --locked --manifest-path .\ModSDK\Cargo.toml -p sh_gunner --target-dir "$env:LOCALAPPDATA\StonehearthModBuild"
```

Close the game and dedicated server that use the DLL, and copy `release/sh_gunner.dll` from the build folder into the target package's `bin` folder. Updating the SDK template won't overwrite the copy you edited in `mods/gunner`.

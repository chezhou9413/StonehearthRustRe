# Dragon Rider

Original Chinese document: [README.md](README.md)

Enable "Dragon Rider" in Mod Manager to call Tideshear and Emberhorn on any map. To experience random islands, sea arches, and waterfall cliffs, create a new town and choose "Windroost Isles". After making camp, point the camera at an open, flat area.

1. Press F6 to enter walking mode. Face an open space and press Q to call Tideshear, or Shift + Q to call Emberhorn. There must be at least 5 × 5 tiles of flat ground nearby. When the camera turns toward the dragon and you see a golden outline and a mounting prompt, press E. Press F to pet it.
2. Press V to switch between the first-person saddle view and the third-person following camera. Press Space to take off; hold it to keep flapping, and release it to glide. The mouse controls pitch and direction, A / D banks, W folds the wings to accelerate, and S brakes and descends. Hold the right mouse button to look around. On a gamepad, press the right stick to switch views.
3. Where there are sea arches, Tideshear faces the nearest arch. You can skim over the water through arches and use the rising wind in the mist in front of waterfall cliffs to climb. On other maps, it faces the direction you were looking when you called it.
4. Press F6 during flight to exit riding mode. The camera stays in the current area of the sky, and Tideshear circles where you left the saddle. To stay on the ground, first hold S above flat ground until you are within 10 tiles of the ground and moving slower than 12 tiles per second, then press E to land. Once landed, press E to dismount; the dragon will take off again from there.

Back in the top-down view, click the dragon's body, wings, or tail to select it, then press E to mount directly. You can also take over flight while it is in the air. When it is landed, select it and press F6 to walk to the saddle. While walking, face open ground and press the corresponding call key to recall your dragon or switch dragons.

## Emberhorn

While riding Emberhorn, aim with the mouse, press R to switch between fire breath and fireballs, and left-click to attack. Both attacks work on the ground and in the air. The dragon's head keeps facing the same direction while you hold the right mouse button to look around. On a gamepad, use LT + Y to call, X to mount, LB to switch attacks, and RT to fire.

- **Fire breath**  Hold the left mouse button to breathe fire continuously; release to stop. Flames extend 30 tiles forward and are 18 tiles wide at the far end. Every 0.25 simulated seconds, they deal 12 base damage to visible enemies within the cone. Corners of walls can block some of the flames.
- **Fireball**  Click to fire one, or hold to fire repeatedly at intervals of 1.2 simulated seconds. Fireballs travel up to 64 tiles and explode on contact with an enemy or obstacle, or at the end of their range. The explosion radius is 4.5 tiles, base damage is 42, and the destruction radius is 2.25 tiles.

Both attacks keep damaged enemies burning. Water blocks flames and extinguishes fireballs. **Be careful when aiming at a town: attacks destroy terrain and blocks of your own completed buildings, and do not return building materials.** Bedrock, other players' buildings, and tiles supporting Hearthlings, zones, ladders, or furniture are protected.

The islands use the original map seeds, site selection, and terrain layers. Changing the seed produces different coastlines and ridges, and you can freely choose a landing area on the same map. We recommend a location with large green plains near mountains and a strait. Version 0.4.0 reworked island generation; start a new map if you have an older version of the islands.

Each player can have one dragon at a time. Saves retain the current dragon type, its ground roost or the point where it circles after dismounting, and its bond status. Use a client and dedicated server with multiplayer protocol 47, and load the same mod version on every multiplayer participant. The dedicated server can use `--biome windroost:biome:skerries`.

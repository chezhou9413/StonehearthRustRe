# Registering Biomes

Original Chinese document: [Biomes.md](Biomes.md)

Declare `"biome_defs": "file(biomes/index.json)"` at the top level of the manifest. One package can add several biomes. The [valley example](examples/foundry/biomes/index.json) inherits the base temperate [ecology table](examples/foundry/biomes/valley.json) and [terrain table](examples/foundry/biomes/terrain.json), and adjusts the summer start day and the proportion of plains.

```json
[
  {
    "id": "foundry:biome:valley",
    "climate": "temperate",
    "ecology": "file(valley.json)",
    "generation": "file(terrain.json)",
    "card": "/stonehearth/data/biome/images/temperate_400x300.png"
  }
]
```

- `id` uses this package's namespace and is globally unique. The three built-in IDs are fixed, and later ones are ordered by load order, with at most 256 including the built-ins. Cross-package references and persistent state use the full identifier.
- `climate` is `temperate`, `desert` or `arctic`, and decides the shared base art and climate rules. `card` is the image on the selection page and must exist in the mounted resources.
- `ecology` provides the name, description, starting season, weather, growth and spoilage multipliers, mining table and season colors. A year has 84 days, and the `start_day` of the four seasons, spring to winter, strictly increases from 0 up to at most 83. Where possible, use `mixins` to inherit an existing table, then override the items you need to change.
- `generation` configures terrain and vegetation. Seasonal palettes can use `water_shallow` and `water_deep` to specify hexadecimal RGB colors for shallow and deep water, for example `"#827343"`. If unspecified, the climate's default water colors are used. Crops can specify preferred seasons for full biome identifiers. For wildlife and pastures, see [Animal rules](Animals-en.md).

## Enclosed caves

See [Starhollow](examples/reedfolk/biomes/index.json). Setting `cavern` generates caverns separated by mountains that reach the ceiling and by arch supports. All kingdoms can choose caves; a kingdom's home settings only determine the default recommendation. The cave ceiling and boundaries are bedrock, and the top layer is hidden in the top-down view. Underground rivers are measured in tiles: `river_spacing` is at least 96, and `river_width` is at least 4 and at most one-third of the spacing.

- `wildlife` distributes animals among riverbanks `bank`, mushroom forests `grove`, and ridges `ridge` according to `habitat`. `base` specifies the base species and skeleton; `name`, `model`, and `scale` specify the localized name, model, and scale respectively; `group` is 1 to 8 animals per group.
- The `entity` of `guardians` references `spawns` in [Combat definitions](examples/reedfolk/biomes/guardians.json); `leash` is the nest guarding range, from 1 to 64 tiles. Peaceful mode does not place guards.
- Cave [glowing plants](examples/reedfolk/flora/tide_large.json) use `sh_core:glow` under `entity_data` to specify `color`, `height`, and `radius`. They stop glowing once fully harvested. [Headlamps](examples/reedfolk/entities/headlamp.json) use the helmet slot and `stonehearth:lamp`, and the light source track turns with the wearer.

## Islands and flying mounts

[Dragon Rider](examples/windroost/biomes.json) provides riding in any biome and separately provides the optional "Windroost Isles" map. Copy `ModSDK/examples/windroost` to `mods/windroost`, then enable it in Mod Manager.

- `archipelago` and `cavern` are mutually exclusive. The original generator creates macro blocks from the map seed, size, and terrain parameters, then divides them into sea along low areas. The plains ratio applies to the remaining land. Strait width and the height difference between shores determine the positions of sea arches and wind channels; the preview and the generated map share the same blueprint.
- `sea` is an integer height above the uppermost seawater tile. `ocean_percent` ranges from 1 to 90 and specifies the height percentile used to divide the sea; the actual water area changes after the coastline is refined. `lift_radius` ranges from 16 to 128 tiles and controls the radius of updrafts in front of high coastal cliffs.
- When `mount.all_biomes` is true, other biomes without a configured mount can also use this mount. If multiple mods provide shared mounts, the last one in load order is used. Models, skeletons, and sound effects are loaded only once.
- `card` specifies the map selection preview. `mount.icon` can separately specify the mount portrait; if omitted, `card` is used. `mount.name` specifies the name shown in the selection panel and riding prompts, and supports mod dictionary entries such as `@windroost.species`.
- `mount.fire_drake` defines a second, fire-breathing mount that uses separate `name`, `icon`, and `model` and shares the skeleton with the normal mount. The model must contain all matrices of the same names. `head` and `mouth` are the model voxel coordinates of the head pivot and the tip of the mouth respectively. A skeleton joint's `fire` specifies its angle while breathing fire; after setting `aim: true`, the head follows the aiming pitch.
- `fire_drake.range` is the fire breath length, and `radius` is half the width of the cone at its far end, in tiles. `power` is the base damage per hit, and `interval_ticks` is the number of simulation steps between damage applications, at 20 steps per second.
- `fire_drake.fireball` is required. `range` is the range, `speed` is flight speed in tiles per second, `radius` and `crater` are the explosion damage radius and block destruction radius respectively, `power` is base damage, and `cooldown_ticks` is the firing interval in steps. For both attacks, the host or dedicated server determines obstruction, burning, and block destruction.
- `mount` specifies the multi-matrix QB's `model`, skeleton table `rig`, tiles per voxel `scale`, rider eye position with the bottom of the claws as origin `seat`, cruising and diving speeds `cruise` and `dive`, and wingbeat period in seconds `flap_seconds`. Audio `sounds` consists of three Ogg files: wing flaps, responses, and wind.
- The [skeleton table](examples/windroost/rig.json) lists parents first. Each `name` corresponds to a unique matrix of the same name in the QB, up to 64. Pivots `pivot` use model voxel coordinates, with Y up and the head facing negative Z. Joints inherit parent rotation by default. `absolute` inherits only the connection point, making it easier to specify separate angles along the wingspan.
- `rest` and `air` interpolate between the ground pose and spread wings. `beat`, `turn`, `brake`, `tuck`, `breath`, `sway`, and `pet` control wing flapping, head tilting or turning, braking, folding wings, breathing, tail wagging, and petting respectively. Angles are in degrees, rotating around X, Y, and Z in that order. `delay` is the phase difference between wing flapping and tail wagging, in radians. `compress` is the shortening ratio along local Z when wings are folded. `blink` is the translation of the eyelid matrix when eyes are closed. `rider_only` parts are only drawn in the local rider's first-person view; third-person view shows the rider sitting in the saddle.

## Map selection and multiplayer

When creating a new map, page through the biome cards. The dedicated server can use `--biome foundry:biome:valley`. DLLs read the current full identifier with `read_string(":biome")`; `send(QUERY, "is_biome", "foundry:biome:valley", 0)` checks whether it matches, and `send(QUERY, "biome", "", 0)` returns this game's catalog number. Saves and multiplayer check the catalog identity; after changing the load order, you can't keep using previously cached numbers.

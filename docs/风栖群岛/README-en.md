# Dragon Rider · Windroost Isles

Original Chinese document: [README.md](README.md)

For the current version, see [Controls and installation](../../ModSDK/examples/windroost/README-en.md) and [Biome API](../../ModSDK/Biomes-en.md). Dragons can be ridden on any map, and the Windroost Isles are randomly generated from the original seeds. The route below is a concept design; actual sea arches, waterfall cliffs, and island positions vary with the seed and site selection.

Offline previews of the actual QB model include [standing](潮剪龙-驻足.png), [wing flapping](潮剪龙-振翼.png), [riding in the saddle](潮剪龙-鞍上.png), an [interaction clip](潮剪龙-互动.mp4), and a [flight clip](潮剪龙-飞行.mp4). The previews use separate lighting; during gameplay, poses are driven by real-time input.

**First-flight goal**  The first time players fly out of the bay, they should dare to let go and let the dragon glide. The second time they return, they should willingly lower the dragon's head and fly beneath the stone arch they went around last time.

![Riding Tideshear through a sea arch](穿过潮门.png)

*Art concept. The reference is the experience in How to Train Your Dragon of building a bond between people and dragons and flying on the wind between islands. Tideshear, the island shapes, and the route are all original designs. The three images show the art direction; the values in this document are for prototype tuning.*

## Leaving the cliff for the first time

Standing beside the lighthouse, you hear the saddle buckles clink. The dragon stretches its head toward the sea, steps back half a pace, and turns its face to look at you with one eye. You hold Space, and it lowers its shoulders. You let go, and it pushes off the ground and leaps.

The grass beneath you suddenly disappears. For the first half second there is only the sound of wind as the sea opens up before you. You can already control pitch. On the first downstroke, both orange wing membranes sweep into your peripheral vision at once, the saddle straps tighten, and your body is lifted. The seabirds ahead split into two groups: one skims the water through the Tide Gate, while the other climbs along the outer wall.

You choose to fly low. Beneath the arch, the light turns colder and the wingbeats gain an echo. The bright exit grows larger, and your wingtips draw two white lines across the water. You burst out, the echo stops abruptly, and the distant Twin Fang Rocks and the full face of the waterfall come into view together. **From takeoff to leaving the arch, the camera stays in the saddle, and control of direction always belongs to the player.**

## One bay, three ways to fly

![A flying bay enclosed by Lighthouse Cliff, Tide Gate, Twin Fang Rocks, and the White Falls](群岛鸟瞰.png)

Follow the image from the bottom left toward the right, then turn into the distance along the right shore. The target for the first lap is about 90 seconds over about 1,500 tiles. Timing is only used to space out scenery. There is no countdown, floating ring, or reset for missing anything.

| Segment | Cues the player should read | Ways to fly |
| --- | --- | --- |
| 0–12 seconds · Lighthouse Cliff | The top of the cliff is about 48 tiles above the sea; wind flags point toward the open waterway | Release after leaving the cliff to glide, or lower the dragon's head to gain speed. Keep 160 tiles of unobstructed water directly ahead |
| 12–28 seconds · Tide Gate | The arch opening is 44 tiles wide and 26 tiles high; the exit is visible from before the entrance | Skim the water through the arch, or go around along the bright outer coast. Leave a 120-tile straight stretch after the exit before turning |
| 28–48 seconds · Twin Fang Rocks | Two sea stacks, one tall and one short, reveal the White Falls behind them | The outside is a wide arc. On the inside, spread the wings to slow down, cut a tight turn through the gap between the rocks, then dive to accelerate |
| 48–65 seconds · White Falls Cliff | Wisps of mist curl upward in front of the cliff, and seabirds rise without flapping | Glide and climb along the windward cliff face. If you miss the wind, flap along the gentle slope; leave room to turn around at the end of the waterway |
| 65–90 seconds · Return to the roost | After crossing a small patch of low cloud, the first things you see are your own wind flag and tower light | Glide back down to the grassy slope from above, or dive once more and fly back through the Tide Gate to see your town |

**Sightseeing** takes the outer route, circling the island with the wind and leaving plenty of time to turn your head. **Skill practice** takes the inner route, aiming to get from the cliff to the White Falls without a single wingbeat. **Exploration** leaves the main route above the White Falls and searches toward the snowy peaks for a second landing spot. The first version will implement the first two routes.

The sea needs enough open space for players to see the next segment clearly. Nearby, wave crests, pine tips, and cliff faces convey speed; in the middle distance, the White Falls and sea stacks provide orientation; far away, blue-gray peaks emphasize height. Bands of fog avoid the arch opening and landing areas. The red roofs in the image represent a settlement built by the player; at the start, only arable land, wood and stone resources, walking slopes, and a grassy slope for takeoff and landing are reserved.

## Riding feel

Use the default controls for first-person walking. Press **F6** to enter walking mode, approach the crouching dragon, and press **E** to mount. The first version is designed for one player riding one dragon.

| Input | Feedback on the ground or in the air |
| --- | --- |
| Space | On the ground, hold to build up power and release to jump. In the air, tap once for a single powerful downstroke, or hold to flap continuously in rhythm |
| Mouse | Left and right indicate the target heading; up and down control pitch. The head and neck respond immediately, then the body rolls to follow. Keep the target direction after the mouse stops moving |
| A / D | Increase banking to the left or right, sustaining the turn. On release, level out smoothly and continue flying along the tangent of the turn |
| W / S | W folds the outer wings to reduce drag, suitable for diving and passing through gaps. S spreads the wings and raises the chest to slow down, suitable for sharp turns and landing approaches. Releasing both keys resumes gliding |
| Hold right mouse button | Look freely beneath the wings, behind you, or at the village. Maintain the original heading while turning your head, and still use A / D to turn. On release, the view catches up with the dragon's head |
| E | Confirm landing at low speed when the landing spot is valid; press again after landing to dismount. Accidentally pressing it in the air does not dismount |
| F | On the ground, stroke the bridge of the nose; while cruising, gently pat the side of the neck. Keep holding the saddle at high speed, while turning, or while avoiding obstacles; do not queue the animation for later |

### Let players know why they are flying well

- **Trade height for speed.** Start tuning cruising speed at 18 tiles/second, cap diving speed at 34 tiles/second, and begin stall warnings below 9 tiles/second. Pulling up after a dive converts speed back into height. Holding W during level flight only reduces drag. With no input, descend slowly; near the sea surface, automatically level out and flap.
- **Speed changes turning radius.** The target radius for a cruising turn is about 30 tiles; the same input at high speed requires a wider arc. Press S to slow down before entering a turn: the dragon spreads its tail fins and lowers its inner wing, then adds a flap when exiting to recover speed. A brief reverse input first removes the existing bank, with the head and tail reacting first.
- **Wingbeats have rhythm.** On the same frame as the key press, the shoulders and back visibly gather strength, and the downstroke provides thrust about 0.15 seconds later. One flap takes about 0.9 seconds. After repeated powerful flaps, breathing becomes heavier and the next flap is weaker. Gliding or riding an updraft restores normal breathing, always retaining one flap for avoiding danger.
- **Skimming water takes skill.** Below the height where wingtips can touch water, banking causes only the lower wingtip to draw a line in the water. The sound of water passes by the corresponding ear. Diving too steeply causes the dragon to spread its wings early and slow down, losing the speed built up during that dive.

### Sit securely while still feeling the weight

The viewpoint is fixed above the front edge of the saddle. While cruising, the highest point of the dragon's head stays within roughly the bottom third of the screen; when raising its head to climb, the neck stretches forward, always leaving the flight path visible. The body can bank about 55°, and by default the horizon tilts at most 10°. Retain the walking mode's 70° vertical field of view, widening smoothly to 76° during dives. Comfort mode keeps the horizon level and the field of view fixed, and turns off saddle bobbing.

Express the large movements of wingbeats through the wing roots, arms, and saddle straps. The camera retains only a slight upward lift. While gliding, you can hear the wing membranes rustle softly; after folding the wings, only a narrow, sharp sound of wind remains. When stalling, the wind suddenly thins, the wingtips tremble, and the dragon gives a short cry and lowers its nose. Hide instruments during normal cruising, showing short prompts only when landing is possible, danger lies ahead, or the player is learning a move for the first time.

## Tideshear

![Tideshear approaching, flying, and resting](潮剪龙.png)

Tentatively, an adult is 12 tiles long with an 18-tile wingspan. Copper-orange dorsal fins extend from between the two horns to the front of the saddle; the rider can look down and see them lie flat one by one. Blue-green back armor blends into the surroundings over the sea, while a flash of bright orange wing membrane when turning lets people in town recognize it. The forked tail fins open and close during turns, correcting direction like a swallow.

### Three steps to getting acquainted

1. **Give it room.** Meet a dragon beside a tide pool with its tail fins tangled in an old fishing net. When you approach its head, it protects its injured tail. The player unties the net from the side and steps back, letting the dragon decide when to approach. If startled into flight, it returns to a visible rock.
2. **Wait for it to touch you first.** Put down a fish; it looks at your hand, then at the fish. Wait until it finishes eating and lowers its head on its own, then press F to extend your hand. It closes the last short distance by bringing its nose toward you. When you return later, it raises its head as soon as it hears your footsteps.
3. **It offers you its left shoulder.** The Carpenter makes the saddle frame, and the Weaver provides the straps. After fitting the saddle on an open grassy slope, it lowers its left shoulder for the first time, revealing the stirrup. When mounting, the camera rises with this movement, and the takeoff prompt appears only after the saddle buckle fastens.

Trust is expressed through three behaviors: approaching on its own, allowing touch, and willingly lowering its shoulder. Repeatedly feeding it fish does not skip these interactions. After the first landing together, it turns back and waits for you to pat its neck. This action is left to the player and does not affect the next takeoff.

### Give it a life of its own when the player gives no commands

| Situation | Visible behavior | Control constraints |
| --- | --- | --- |
| Player moves around to the side | Eyes follow first, head and neck turn in stages, and front claws only move when the angle is exceeded | Stand steadily during ground interaction to prevent the target from constantly sliding away |
| Detects an updraft | Turns its head toward the incoming wind, slightly raises the outer wing, and gives two soft calls | Only indicates direction; the player decides whether to turn |
| Too close to a cliff | Folds the wing nearer the wall first, swings its tail fins in the opposite direction, and tenses its shoulders and back | Brushing a wingtip against something costs speed. Deflect along the rock face only when the body is about to collide, retaining control of direction |
| Lands after repeated powerful flaps | Braces its front claws on the ground, chest and belly heave, shakes water off its wing membranes, then slowly folds its wings | Breathing intensity carries over from the exertion of the preceding flight; allow the player to dismount immediately |
| Unmounted after returning to town | Sunbathes on sunny days, hides its head under a wing in rain, and returns to its usual roost at dusk | Only stays at roosts large enough for it, keeping Hearthling paths and rooftops clear |

First create six full-body animations: takeoff, downstroke, glide, folding wings, braking, and landing. Layer looking, breathing, blinking, neck turning, and tail corrections on top. Both shoulders drive the wing elbows, with wing wrists and outer wings following slightly later. Feet must make solid contact with the ground during takeoff and landing. In first person, prioritize preventing clipping between horns, neck, wing roots, hands, and saddle buckles.

## Let flight change the town

The first town objective is to **light the homecoming beacon on the opposite shore**. See an abandoned tower foundation from above the White Falls, find a platform to land on, and fly over carrying a wick and lamp oil made in town. After landing and installing it, the relative positions of the two lights indicate the way home at night. Hearthlings raise a wind flag on the home lighthouse in the same color as the dragon's wings. From then on, the route bears a change the player made themselves.

In the first version, the dragon carries only one quest item. Carpenters, Weavers, and ground haulers remain useful. If more dragon species are added later, first use the same route to test their differences; for example, a broad-winged heavy dragon could use the White Falls wind to carry cargo but would have to go around the inside turn at Twin Fang Rocks. Breeding, aerial combat, and large-scale transport come after the riding experience is stable.

## Project integration and development order

The suggested mod directory is `mods/windroost`, and the biome identifier is `windroost:biome:skerries`. The first version starts by creating a new islands map. The following distinguishes existing capabilities from parts that need development.

| Location | Can reuse | Needs to be added |
| --- | --- | --- |
| Mod content | [Biomes](../../ModSDK/Biomes-en.md), recipes, events, dictionaries, and model assets | Dragon appearance, animations, flight parameters, introduction events, saddles, roosts, tower lights, and route landmarks. Manage dragons as independent companions, avoiding pasture slaughter processes |
| Terrain | Seeds, terrain parameters, and water settings from [map generation](../../ModSDK/MapGeneration-en.md) | Elevations in the existing `map_features` are read-only. First use a fixed island layout and voxel landmarks to create genuinely hollow arches, adding the necessary terrain writing capabilities. Randomize only surrounding reefs, vegetation, and side routes; previews and map creation share the seed |
| Client | Mouse capture, interaction, input switching, and field of view from [walking mode](../../crates/sh_client/src/app/walk.rs) | Saddle viewpoint, independent head turning, local poses, sound effects, and preloading chunks ahead. First-person view and observers share the same dragon pose |
| Simulation and multiplayer | [Fixed simulation steps](../../crates/sh_sim/src/calendar.rs), voxel world, saves, and multiplayer definition verification | Rust handles lift and drag, airflow, riding occupancy, and continuous collisions. The host or server is authoritative; clients predict local controls and correct smoothly. The existing [flight.rs](../../crates/sh_sim/src/world_gameplay/flight.rs) handles projectiles; riding needs a separate movement state |

At high speed, each 0.05-second simulation step advances up to 1.7 tiles, so detection must cover the entire movement segment. Block solid voxels using swept volumes for the body and rider; wingtips predictively fold separately. Before landing, check slope, clearance, braking distance, and dismount position. If the landing spot is occupied, explain why and let the player continue flying. If the player exits walking mode in the air or disconnects, the dragon takes over gliding and goes to the nearest valid roost. Saves retain companion identity, trust stage, position, speed, and roost; loading releases old connection occupancy and lands safely.

### Which part to do first

1. **First, complete the flight from Lighthouse Cliff to Tide Gate.** Use a simplified dragon body and fixed terrain for takeoff, gliding, diving, pulling up, free looking, and landing. Players can choose to fly through the arch or go around it, and can turn around and fly through again from the opposite direction. Tune this segment before creating the entire map.
2. **Next, make the dragon readable.** Complete animations and sounds. With prompts hidden, players should still be able to tell from wingtips, breathing, and wind when to slow down, when to use the wind, and when to rest. Check whether players can track the exit during consecutive sharp turns.
3. **Finally, connect back to the town.** Integrate introductions, saddle making, the homecoming beacon, the complete islands, saving, and multiplayer. During acceptance testing, confirm that two people cannot ride the same dragon simultaneously, observers see synchronized takeoffs and landings, and the town continues to run normally after returning to the top-down view.

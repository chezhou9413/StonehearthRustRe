# Prepare Carefully

Original Chinese document: [README.md](README.md)

For the Stonehearth Rust playtest with support for the starting editor. The client and dedicated server matching this package use multiplayer protocol 47. Prepare Carefully is a data-only mod and does not require trusting native code.

1. Place `mods/prepare_carefully` in the playtest directory. Open "Mod Manager", rescan, enable "Prepare Carefully", then save and reload.
2. Create a new world, select a new Hearthling in the starting roster, and click "Prepare Carefully". You can rename them, change their appearance, adjust Mind, Body, and Spirit, or search for and select traits. Appearance options differ between races.
3. Click "Apply changes" to lock this Hearthling, keeping their settings when the whole party is rerolled. Closing the editor directly discards the current changes. Veterans setting out again retain their existing profiles.
4. On the supplies page, first select a starting pack, then click "Prepare Carefully" to add items from the catalog. Adjust quantities and gold on the right-hand page. "Reset to preset" restores the current pack. Switching preset packs clears custom supplies. Tools, materials, and expedition supplies provided separately by the kingdom are issued according to their own rules.

Each base attribute ranges from 1 to 6 points, and the UI also shows the attributes at the time of making camp. Each Hearthling can have up to 6 traits, subject to gender and mutual exclusion rules. Each town can have up to 500 custom supply items in total and up to 10000 gold. See [data/preparation.json](data/preparation.json) for the limits on traits, supplies, and gold.

All multiplayer participants must enable the same version and configuration. The host determines the number of Hearthlings per town. Clients can edit their own members and supplies, which the host or dedicated server validates when making camp.

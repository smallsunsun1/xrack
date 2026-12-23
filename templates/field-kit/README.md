# XRack Field kit

Open this directory in Studio and press **Play**. The menu and equipment panel are ordinary XRack components in [ui/hud.xr](ui/hud.xr). Change the interface in your code editor and preview the component with the XRack extension. The scene, actor scripts and controls remain editable in Studio.

1. Choose **Enter the board**. Move with WASD or the arrow keys. Press Space near the gate to interact.
2. Open **Equipment**. Buy a blade for 10 coins, equip it and save. A new profile starts with 35 coins.
3. Select **Arena** and try the combat action. Answer the dialogue prompt when it appears. The blade and wallet follow the player into the arena.
4. Select **Platforms**. Move with A and D, climb with W and S, and press Space to jump. Hold S and press Space to drop through a one-way platform.
5. Choose **Go back** to pop the current scene. Use **Load** in the equipment panel to restore a saved checkpoint.

[play.json](play.json) maps the captain to the local scene actor and declares portable components, the shared wallet, shop offers and transition duration. Scene files own transforms and local gameplay. Add a unique `save_id` to keep desktop saves across installation moves. Without one, the installed player uses a separate slot per installation path.

The [scripts](scripts) folder contains linked XRack actor components. The player mounts the same HUD in desktop and mobile builds. The [translation catalog](ui/i18n/catalog.toml) contains English and Simplified Chinese.

## Inspect a shared animation

In **Arena**, actors 1 and 2 use [crew.xr](scripts/crew.xr) and the same [Hero state machine](hero.xrmotion). Entering the scene or pressing Space sends one deferred crew message. Both actors enter state 3. A timer gives control back to automatic movement and combat after 24 ticks for actor 1 and 32 for actor 2. The second actor overrides `hold-frames` through **ActorInputs**.

Select either actor in Studio and open **Blueprint → Component API → Fields → Variables**. During Play, inspect the per-actor `received` count and `last-state`. In **Animation → Graph**, choose a state and press **Travel**. **Auto** releases the destination. The script can also issue a new request.

To try state replication, launch `serve-state --project <folder> --level arena` and join its printed address with `read-state --address <address>`. Open two clients at once to get separate seats. Each sees its own actor and public actor 3. The first seat can send left, right and interact. The second can send interact. Remote connections require an external server identity, certificate policy and seat table. Keep them outside this folder.

## Source files

The patrol and combat scenes use the XRack editor examples. Board and platform scenes use XRack's tile, sensor and animation fixtures. The three sprite sheets come from Beacon Relay. The beacon model and prism come from the Studio samples. The short stereo effect is a synthesized test signal. These files are distributed with XRack under MIT or Apache-2.0.

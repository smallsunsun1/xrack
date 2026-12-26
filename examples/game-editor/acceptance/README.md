# Watchtower

This rehearsal builds a playable Studio project from the Field Kit and the Emberwatch Warden. The inputs and camera track live here. The script uses the same Studio commands as a developer installing a kit. Generated bundles and recordings stay out of source control.

## Play the installed game

Run from the XRack repository root. Choose a new output directory for each rehearsal.

```sh
bazel build --config=fast-ui //:studio
studio="$(bazel info bazel-bin)/crates/xrack-game-editor/xrack-studio"
python3 examples/game-editor/acceptance/rehearse.py --studio "$studio" --output .tools/watchtower
"$studio" --project .tools/watchtower/Watchtower.xrgame
```

Open **arena** and press **Play**. The two-shot introduction ends after two seconds. The Warden continues to pursue its target during the sequence. Open **3D Edit → View → Sequencer** to inspect the shots. The neighboring **board** and **platform** levels exercise inventory and movement.

## What a passing run proves

| Check | Required outcome |
| --- | --- |
| Shop and equipment | Buy the blade, equip it and check that 25 gold remains |
| Platform controls | Press and release the movement key across a fixed-step boundary |
| Encounter | Bind the Warden to placement 4, play 175 steps and require a real ability activation in the installed actor trace |
| Sound routing | Send the board sound through a named bus with a half-gain insert. Compare the output with the dry signal and installed WAV |
| Distribution | Cook and install to a new directory, verify each recording against both the source and installed game |
| Negative control | Change the Warden's health in the temporary source and require the original tape to fail at tick 1 |

The output contains `Watchtower.xrgame` and three local action recordings. Open a recording in Studio or verify it from the shell.

```sh
"$studio" --project .tools/watchtower/Watchtower.xrgame --verify-replay .tools/watchtower/arena.xrreplay
```

For a release check, pair this rehearsal with the full [Emberwatch campaign](../../emberwatch/README.md). Its playthrough compares generated Rust and interpreted XRack through combat, purchases, upgrades, cold restore and the boss encounter.

```sh
bazel test --config=fast-ui //examples/game-editor:watchtower_test //examples/emberwatch:playthrough_test //examples/game-editor:studio_test //examples/game-editor:export_test
```

Add new interactions to [trials.json](trials.json) with a concrete expected outcome. Preserve a negative control for each new class of replay data.

# deckcore

Shared Rust core for Steam Deck tools. Used by [Did I stutter?](../did-i-stutter) and [Tuneup](../tuneup).

**Status: early.** Nothing has been tried on a real Deck yet. `DeckFrameSource` follows a game's frame times through gamescope, and `DeckControls` reads TDP and the GPU clock mode from sysfs. The fps cap and scaling always read as `None`, and writing settings returns `NotImplemented`.

Frame-time capture needs Game Mode and a gamescope with `gamescope_control` version 6. Check with `gamescope --version`: 3.16.23.5 has it, 3.16.14 does not.

| Module | Purpose | Units |
| --- | --- | --- |
| `frametime` | Frame-time capture | ns (monotonic clock) |
| `controls` | TDP, GPU clock, fps cap, resolution and FSR | mW, MHz, fps, px |

Writing settings needs the `write` cargo feature, which is off by default. Did I stutter? builds without it and so cannot change settings through deckcore.

```bash
cargo test --all-features
```

# deckcore

Shared Rust core for Steam Deck tools. Used by [Did I stutter?](../did-i-stutter) and [Tuneup](../tuneup).

**Status: scaffolding.** Types and traits exist; every hardware call returns `NotImplemented`.

| Module | Purpose | Units |
| --- | --- | --- |
| `frametime` | Frame-time capture | ns (monotonic clock) |
| `controls` | TDP, GPU clock, fps cap, resolution and FSR | mW, MHz, fps, px |

Writing settings needs the `write` cargo feature, which is off by default. Did I stutter? builds without it and so cannot change settings through deckcore.

```bash
cargo test --all-features
```

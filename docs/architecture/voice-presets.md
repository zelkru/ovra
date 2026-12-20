# Voice presets

The [scene catalog](../../crates/ovra-scene/src/presets.rs) owns the stable
IDs, names, descriptions, picker order, default ID and safety limiter. Both
desktop pickers read this catalog. The scene file stores the actual processor
settings. The desktop keeps the last selected ID per strip in `ui.toml` for
display. Opening an existing scene does not reapply the preset.

## First launch

[Desktop setup](../../crates/ovra-app/src/voice.rs) starts from the default
console, adds A1 monitoring to the first hardware input, keeps its B1 route
and applies `fifine-am8-podcaster`. Every hardware input gets a limiter.
The default limiter ceiling is -1 dB and its release is 60 ms.

## Why the application paths differ

The desktop and scene helpers previously had separate catalogs with matching
IDs but different sound. Sharing the picker entries removes duplicate copy.
Preserving the two tuning paths avoids changing the sound of existing desktop
workflows when a preset is selected again.

| Setting | Desktop picker | Scene helper |
|---|---|---|
| Fifine AM8 podcaster | 80 Hz high-pass, +3 dB at 130 Hz, gate at -52 dB | 70 Hz high-pass, +4 dB at 120 Hz, gate at -45 dB |
| Natural | 70 Hz high-pass, gate at -58 dB, compressor at -24 dB | 80 Hz high-pass, gate off, compressor at -18 dB |
| Broadcast | Three EQ bands, 4:1 compression | Five EQ bands, 3.5:1 compression |
| Bright and clear | Three EQ bands, presence at 3 kHz | Four EQ bands, presence at 4 kHz |
| Off | Disables gate, EQ and compressor. Keeps existing inserts. | Disables gate, EQ and compressor. Removes the de-esser and resets the limiter. |

Desktop presets preserve dynamics timing and existing insert order, bypass,
mix and settings. A missing de-esser is appended for any preset except Off.
A missing limiter is appended after that. The session validates the edited
scene before publishing it. An edit exceeding the insert limit is rejected.

The scene helper resets the enabled dynamics settings, keeps plugins in
order, adds a requested de-esser at the start when space permits and puts
the limiter last. With seven plugins, the eighth slot goes to the limiter.
With eight plugins, applying a preset returns `false` and leaves the strip
unchanged. Unknown IDs leave the strip unchanged in both paths.

## Verification

```sh
cargo test -p ovra-scene --lib presets::
cargo test -p ovra-app voice::
```

The tests cover catalog coverage, desktop timing and insert retention, the
first-run scene, limiter defaults, plugin capacity, invalid IDs and scene
validation. Before unifying the tuning paths, compare level-matched voice
samples and decide how to handle custom timing and bypassed inserts.

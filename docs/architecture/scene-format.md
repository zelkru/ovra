# Scene Format

Scenes are TOML documents, version 1. Unknown fields are rejected so typos
surface immediately. Files are written atomically (temporary file plus rename).

## Example

```toml
version = 1
name = "Podcast"

[engine]
sample_rate = 48000
buffer_frames = 0          # 0: chosen by the profile
profile = "balanced"       # safe | balanced | performance
clock_bus = "A1"

[[strip]]
id = "voice"
name = "Voice"
kind = "hardware"          # hardware | virtual
device = { name = "Shure MV7" }
input = { layout = "mono", channels = 0 }
gain_db = 0.0
pan = 0.0
routes = ["A1", "B1"]
gate = { enabled = true, threshold_db = -48.0 }
compressor = { enabled = true, threshold_db = -20.0, ratio = 3.0 }

[strip.eq]
enabled = true
bands = [
  { enabled = true, shape = "high-pass", freq = 80.0, q = 0.707 },
  { enabled = true, shape = "peak", freq = 3500.0, q = 1.0, gain_db = 2.5 },
]

[[bus]]
id = "A1"
name = "Headphones"
kind = "physical"          # physical (A) | virtual (B)
device = { name = "Headphones" }

[[bus]]
id = "B2"
name = "Class Mic"
kind = "virtual"
device = { name = "CABLE-B Input" }
privacy = true             # muted at every start, opened explicitly
```

## Reference

### `[engine]`

| Field | Type | Default | Notes |
|---|---|---|---|
| `sample_rate` | integer | 48000 | Requested rate; the clock device decides in the MVP |
| `buffer_frames` | integer | 0 | 0 lets the profile decide |
| `profile` | string | `balanced` | `safe`, `balanced`, `performance` |
| `clock_bus` | string | `"A1"` | Bus whose device drives the engine |

### `[[strip]]`

| Field | Type | Default |
|---|---|---|
| `id` | string, unique | required |
| `name` | string | required |
| `kind` | `hardware` or `virtual` | required |
| `device` | `{ name, backend? }` | none (first hardware strip uses the default input) |
| `input` | `{ layout = "mono", channels = N }` or `{ layout = "stereo", channels = [L, R] }` | stereo 0, 1 |
| `gain_db` | -60 to +12 | 0 |
| `pan` | -1 to 1 | 0 |
| `mute`, `solo`, `mono` | boolean | false |
| `routes` | list of bus ids | empty |
| `gate`, `compressor` | tables | disabled |
| `eq` | `{ enabled, bands = [...] }`, up to 8 bands | disabled |

EQ band shapes: `peak`, `low-shelf`, `high-shelf`, `high-pass`, `low-pass`,
`band-pass`, `notch`.

### `[[bus]]`

| Field | Type | Default |
|---|---|---|
| `id` | string, unique | required |
| `name` | string | required |
| `kind` | `physical` or `virtual` | required |
| `device` | `{ name, backend? }` | none (clock bus uses the default output) |
| `gain_db` | -60 to +12 | 0 |
| `mute`, `mono` | boolean | false |
| `privacy` | boolean | false |
| `eq` | as for strips | disabled |

## Importing from Voicemeeter

`ovra import-vm <settings.xml> [-o scene.toml]` converts a Voicemeeter Banana
settings file (for example `VoicemeeterBanana_LastSettings.xml`) into a scene.
The importer is also available as `ovra_scene::import::voicemeeter::from_voicemeeter_xml`,
which returns the scene together with a list of notes describing anything that
was approximated or left out. The imported scene is always validated.

### What is mapped

| Voicemeeter | Ovra |
|---|---|
| Hardware inputs 1 to 3 | Strips `hw-1` to `hw-3`, device from `InputDev`, name from `LabelStrip`, else derived from the device name |
| Virtual inputs | Strips `virtual-1` ("Voicemeeter Input") and `virtual-2` ("Voicemeeter AUX") |
| Fader, mute, solo, mono | `gain_db` (clamped to the fader range), `mute`, `solo`, `mono` |
| `busa`, `busa2`, `busa3`, `busb`, `busb2` | `routes` to `A1`, `A2`, `A3`, `B1`, `B2` |
| Gate (threshold, damping, attack, hold, release) | `gate`; enabled when the threshold is above -60 dB |
| Compressor (threshold, ratio, knee, attack, release, output gain) | `compressor`; enabled when the ratio is above 1 |
| Virtual strip bass, mid, treble | `eq`: low shelf at 100 Hz, peak at 1 kHz, high shelf at 10 kHz (only when a gain is non-zero) |
| Outputs A1 to A3 | Physical buses with the device from `OutputDev` |
| Outputs B1 and B2 | Virtual buses without a device |
| Bus fader, mute, mono, EQ on | `gain_db`, `mute`, `mono`, `eq.enabled` |
| Bus EQ cells (channel 1) | `eq.bands`; the other channels are ignored |
| WDM buffer size | `engine.buffer_frames` |

Voicemeeter writes the same `Strip` element several times with different
attribute sets; the importer merges them. A device named `-` means "not
assigned": the strip or bus is kept without a device and a note is added.

### Approximations

- The Audibility knobs are macros over the gate and compressor. A positive value enables the corresponding processor with the stored parameters.
- The compressor knee is stored as 0 to 1 and is scaled to 0 to 12 dB.
- Bus EQ filter types follow the order peak, low pass, high pass, low shelf, high shelf, band pass, notch; other types are skipped with a note.

### Not imported

VBAN streams, MIDI mapping, recorder settings, ASIO patch insert and composite
patching, panner positions (Color, Mod, 3D panel, Intellipan), limiter
thresholds, bus delay and trim, and bus modes. Each of these is reported in the
notes when present. No bus is marked as a privacy bus automatically; review
the result and set `privacy = true` on the bus that feeds communication tools.

## Device matching

Device names match case-insensitively; an exact match wins over a substring
match, so `"CABLE Input"` never resolves to `"CABLE Input 16ch"`.

## Limits

32 buses (routing is a 32-bit mask in the engine), 64 strips.

## Versioning

`version` increases on any incompatible change. The loader migrates older
versions forward and never writes an older version.

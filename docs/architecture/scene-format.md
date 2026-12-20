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

## Device matching

Device names match case-insensitively; an exact match wins over a substring
match, so `"CABLE Input"` never resolves to `"CABLE Input 16ch"`.

## Limits

32 buses (routing is a 32-bit mask in the engine), 64 strips.

## Versioning

`version` increases on any incompatible change. The loader migrates older
versions forward and never writes an older version.

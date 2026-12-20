# Plugin Hosting

Plugin hosting replaces Voicemeeter's Patch Insert workflow. A user adds a
reverb to the microphone by choosing "Add insert" on the strip and picking the
plugin file. No second application, no virtual ASIO patching, no fixed buffer.

## Formats

CLAP and VST3, both in-process for audio. VST2 is not supported; picking a
VST2 `.dll` returns an error that points to the `.clap` or `.vst3` file most
vendors ship next to it. LV2 is considered for v1.x. Evidence in
[research/plugin-hosting.md](../research/plugin-hosting.md) and
[ADR 0007](../adr/0007-plugin-formats.md).

Verified on Windows with TAL-Reverb-4 in both formats: load and activation at
48 kHz with 256-frame blocks, audible tail with finite output, and state saved
and restored byte for byte (CLAP 641 bytes, VST3 889 bytes).

## Components

```text
ovra-plugin
 ├─ scan/        file description, search paths, cache, blocklist, out-of-process scanner
 ├─ clap.rs      clack-host integration
 ├─ vst3/        host objects and module loading over the `vst3` bindings
 ├─ instance.rs  format dispatch: PluginControl + PluginProcessor
 └─ bin/ovra-scan.rs

ovra-graph/inserts.rs   InsertChain: ordered slots shared by built-ins and plugins
ovra-engine/plugins.rs  PluginHost: control halves, state capture, shutdown
```

## Split instances

Every plugin is loaded as two halves:

| Half | Thread | Responsibilities |
|---|---|---|
| `PluginProcessor` (`Send`) | Audio | `process`, `reset`, latency readout. Preallocated buffers; blocks longer than the configured maximum are split. |
| `PluginControl` (not `Send`) | Control | Parameters, wait-free parameter queue to the audio half, state save and load, shutdown. |

The graph sees the audio half as an `ExternalProcessor`. The engine's
`PluginHost` tags it with an instance id and keeps the control half. A plugin
that reports an error is bypassed for the rest of its life instead of
panicking the audio thread.

## Insert chain

Every strip and bus owns an `InsertChain` of up to 8 slots. A slot holds a
built-in processor (de-esser, limiter) or a plugin and has bypass and a
wet/dry mix. Strips run inserts after the compressor and before the fader;
buses run them after the EQ and before the bus gain. A plugin that cannot be
loaded leaves its slot as a pass-through, flagged as unavailable, so a missing
plugin never mutes a channel.

## Lifecycle

1. The session builds a graph. For each plugin slot the graph asks the
   factory with a `PluginRequest` (slot location, sample rate, maximum block).
2. `PluginHost` loads the plugin from the path stored in the scene (no scan
   needed), restores the saved state, and returns the audio half.
3. The new graph reaches the audio thread through the graph swap ring (see
   [Audio Engine](audio-engine.md#graph-replacement)).
4. The retired graph returns through the graveyard ring. The host takes its
   plugin processors, matches each with its control half, and shuts the pair
   down in the order the format requires.
5. On stop, the engine swaps in a plugin-free graph and waits up to 250 ms for
   the running one to come back, so plugins are always closed properly.

## State

Plugin state is stored in the scene as a base64 blob in the slot's `state`
field. The blob is opaque: CLAP state is the plugin's own bytes; VST3 state is
`OVR3` followed by length-prefixed component and controller state. The session
captures the state of every live plugin before saving, before any structural
edit, and before undo or redo, so the reverb settings a user dialed in survive
restarts and history.

Structural edits currently re-instantiate plugins from the captured state, so
a reverb tail is cut when inserts or processors are added or removed.
Carrying live instances across graph swaps is planned.

## Scanning and file picking

- `describe_file(path)` accepts a `.clap` file, a `X.clap` folder, a `.vst3`
  bundle, or the binary inside a bundle, and returns its plugin classes. This
  is the path behind the file picker.
- Library scans always run out of process through `ovra-scan`, one plugin per
  run with a 5 second timeout. Results are cached on path, size, and
  modification time; failures go to a blocklist and are retried when the file
  changes. VST3 `moduleinfo.json` is read without loading when present.
- Extra search folders come from `OVRA_PLUGIN_PATH` (a path list), in addition
  to the standard CLAP and VST3 locations.

## Latency

Plugin latency is reported per slot and summed per strip and bus
(`Mixer::strip_insert_latency`, `bus_insert_latency`). Path alignment across
buses is planned for M4.

## Not yet implemented

- Plugin editor windows (VST3 `IPlugView`, CLAP `gui`).
- Linux run loop integration (`Linux::IRunLoop`, CLAP fd and timer support).
- VST3 `IMessage` between processor and controller.
- MIDI and note events, sidechain buses, transport beyond a fixed tempo.
- Per-plugin sandbox processes.

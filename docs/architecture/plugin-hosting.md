# Plugin Hosting

Plugin hosting replaces Voicemeeter's Patch Insert workflow. A user adds a
reverb to the microphone by clicking an empty insert slot and choosing a
plugin. No second application, no virtual ASIO patching.

## Formats

CLAP and VST3, both in-process for audio, both from milestone M4. VST2 is not
supported and never will be. LV2 is considered for v1.x. Evidence in
[research/plugin-hosting.md](../research/plugin-hosting.md).

## Components (`ovra-plugin`)

```text
ovra-plugin
 ├─ scan/      out-of-process scanner protocol, cache, blocklist
 ├─ clap/      clack-host integration
 ├─ vst3/      safe wrapper over the `vst3` COM bindings
 ├─ editor/    native editor windows, Linux run loop integration
 └─ chain.rs   InsertChain: ordered slots shared by built-ins and plugins
```

### Insert chain

Every strip and bus owns an `InsertChain` of up to 8 slots. A slot holds a
built-in processor or a plugin instance and has bypass, wet/dry mix, and an
"added latency" readout. The chain is part of the scene; plugin state is stored
as a base64 blob (VST3 component plus controller state, CLAP `state`).

### Scanning

The `ovra-scan` helper binary loads one plugin at a time, reports its
descriptor as JSON on stdout, and exits. The control thread runs it with a
5 second timeout per plugin. Results are cached keyed on path, modification
time, and size; failures go to a blocklist the user can clear. VST3
`moduleinfo.json` is read directly when present, so most VST3 plugins are
never loaded during a scan.

### Lifecycle

1. The control thread instantiates the plugin on the main thread, configures
   sample rate and maximum block size, and activates it.
2. The instance is sent to the audio thread inside a new chain through the
   command queue. The previous chain returns the same way for destruction off
   the audio thread.
3. Parameter changes from the interface or automation travel as
   sample-accurate events (CLAP events, VST3 `IParameterChanges`).
4. Editor windows are floating, owned by the main window, created with winit
   and attached through the native handle (`HWND`, X11 window id).

### Latency and compensation

Reported plugin latency is shown per slot and per strip. Paths summing into the
same bus are aligned by delaying shorter paths (M4). A low-latency monitoring
switch bypasses slots whose latency exceeds a threshold, for singing over a
reverb with lookahead.

### Fault handling

- Scanning is always isolated.
- A plugin that panics or returns invalid data is bypassed and flagged; the
  chain continues.
- v1 adds an optional sandbox process per plugin with shared-memory audio and
  synchronous per-block calls, enabled per slot.

### Linux specifics

Editors run on X11 or XWayland. The host implements `Linux::IRunLoop` for VST3
and `posix-fd-support` plus `timer-support` for CLAP, driven by the main event
loop.

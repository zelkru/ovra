# Research: Plugin Hosting

Status: current as of 2026-12-19. [V] verified against the cited source;
[K] established domain knowledge, not re-verified.

## Formats

| Format | Decision | Rationale |
|---|---|---|
| CLAP | MVP | Plain C ABI, explicit thread model, sample-accurate events. Host via `clack-host` (MIT/Apache, "feature-complete", API may still break: pin a git revision). [V] https://github.com/prokopyl/clack |
| VST3 | MVP | VST 3.8 SDK is **MIT** since 2025-10-29 [V]. Host via `vst3` crate 0.3 (coupler-rs, raw COM bindings, MIT/Apache) with an in-house safe wrapper. Avoid `vst3-sys` (GPLv3). `vst3-host` is a useful reference, not a dependency. https://steinbergmedia.github.io/vst3_dev_portal/pages/VST+3+Licensing/VST3+License |
| VST2 | Never | No licenses issued since 2018; the 2025 relicensing covers VST3 only. [V] |
| LV2 | v1.x | `livi` 0.7 is a work in progress; most Linux plugins now ship CLAP or VST3. [V] https://docs.rs/livi |

## VST3 host obligations [K]

- Factory: `GetPluginFactory`, `IPluginFactory{,2,3}`, `setHostContext(IHostApplication)`.
- Processing: `IComponent`, `IAudioProcessor` (`setupProcessing`, `setBusArrangements`,
  `getLatencySamples`, `process`).
- Controller: `IEditController`, single-component and split-controller cases,
  joined with `IConnectionPoint`; host `IMessage` and `IAttributeList`.
- Host objects: `IComponentHandler` (watch `restartComponent(kLatencyChanged)`),
  `IParameterChanges` / `IParamValueQueue`, `IEventList`, memory `IBStream`.
- Editor: `IPlugView`, `IPlugFrame`, and on Linux `Linux::IRunLoop` (mandatory). [V]

## Scan locations

VST3 [V]:
- Windows: `%LOCALAPPDATA%\Programs\Common\VST3\`, `C:\Program Files\Common Files\VST3\`, `<app>\VST3\`
- Linux: `~/.vst3/`, `/usr/lib64/vst3/`, `/usr/lib/vst3/`, `/usr/local/lib64/vst3/`, `/usr/local/lib/vst3/`, `<app>/vst3/`
- First occurrence of a class UID wins. Recurse and follow symlinks.
- Prefer `Contents/moduleinfo.json` (SDK 3.7.5+) to loading the binary.

CLAP [K]:
- Windows: `%COMMONPROGRAMFILES%\CLAP`, `%LOCALAPPDATA%\Programs\Common\CLAP`, `%CLAP_PATH%`
- Linux: `~/.clap`, `/usr/lib/clap`, `$CLAP_PATH`

## Editors

- Floating top-level windows per editor, owned by the main window; never embedded in
  the wgpu surface for the MVP. Create with winit, pass the native handle via
  `raw-window-handle` (`HWND` / X11 window id).
- Linux: X11/XWayland only. VST3 3.8 adds `IWaylandHost` but requires a nested
  compositor and almost no plugins support it. [V]
- All GUI and controller calls on the main thread; drive Linux fd and timer
  callbacks (`IRunLoop`, CLAP `posix-fd-support`, `timer-support`) from the main loop.

## Isolation and latency [K]

- **Always scan out of process** with a timeout and a blocklist keyed on path,
  mtime, and hash. Scanning is the most common crash.
- In-process audio for the MVP. v1 adds an optional per-plugin sandbox
  (shared memory plus futex/event, synchronous within the block: about 10 to 50 µs
  per call, no added buffering).
- Plugin delay compensation: read `getLatencySamples()` / CLAP `latency.get`,
  re-query on change (requires deactivate/reactivate on the main thread).
  Align parallel paths summing into the same bus. Display added latency per strip
  and offer a low-latency monitoring mode that bypasses high-latency plugins.
- Activate with the device maximum block size; pass variable block sizes up to it.

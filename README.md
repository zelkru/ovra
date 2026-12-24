<p align="center">
  <img src="docs/assets/ovra.svg" alt="Ovra" width="100%">
</p>

<p align="center">
  <strong>A real-time audio mixer for Windows and Linux.</strong><br>
  Monitor your microphone, shape your voice and choose what your audience hears.
</p>

<p align="center">
  <img src="docs/assets/voice.png" alt="Ovra Voice view with microphone and headphone selectors, a voice preset, gain, input meter and monitoring controls" width="560">
</p>

## Run Ovra

Ovra is in active development. Install the [build prerequisites](docs/development/building.md)
and run the desktop app from the repository root.

```sh
cargo run --release -p ovra-app
```

Start in **Voice**. Select your physical microphone and headphones, then use
**Hear myself** to toggle monitoring. If you hear an echo, check that another
mixer is not monitoring the same microphone.

On Windows, closing the window keeps audio running in the notification area.
Click the Ovra icon to reopen it. Right-click and choose **Quit Ovra** to stop
the engine and exit.

## Mixer controls

Use the menu in the top right to switch views.

- **Voice** puts the first hardware microphone, gain, preset, limiter and mute in one window.
- **Mixer** shows the other inputs and outputs. Send a channel to headphones, a stream or a call.
- **Advanced** adds EQ, dynamics, plugin inserts, snapshots and device diagnostics.
- **Mini** keeps levels and mute controls on top of other windows.

Private buses start muted on every launch. Scenes store routing and processing
in a readable TOML file. Linux supports PipeWire virtual devices. The native
Windows virtual driver is still in development.

## Command line

```sh
cargo build --release -p ovra-cli
./target/release/ovra devices
./target/release/ovra init scene.toml
./target/release/ovra check scene.toml
./target/release/ovra run scene.toml
```

`ovra import-vm` converts a Voicemeeter Banana settings file into a scene and `ovra latency`
measures round-trip latency through a loopback; see `ovra --help`.

[Documentation](docs/README.md) · [Roadmap](docs/planning/roadmap.md) · [MIT license](LICENSE)

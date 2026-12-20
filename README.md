# Ovra

**A real-time audio mixing console for Windows and Linux.**

Ovra sits between every audio source and destination on your computer:
microphones, applications, headphones, speakers, and the virtual microphones
your streaming and meeting apps listen to. Route anything anywhere, shape your
voice with studio-grade processing, and do it with latency low enough to sing
over.

> Status: early development (milestone M1, engine foundation). The engine and
> command-line front end run on real devices; the desktop application is next.
> See [docs/planning/status.md](docs/planning/status.md).

## Highlights

- **Strips and buses.** Hardware and virtual input strips, physical (A) and
  virtual (B) buses, and a routing matrix on every strip.
- **Voice processing.** Gate, 8-band parametric EQ, and soft-knee compressor on
  every strip; EQ on every bus. A Broadcast Voice preset to start from.
- **Privacy buses.** Mark the bus your class or meeting listens to as private:
  it starts muted on every launch and opens only on purpose.
- **Real-time safe engine in Rust.** No locks, no allocation, no I/O on the
  audio path. Click-free ramps on every control.
- **Plain-text scenes.** Your whole console in one readable TOML file that works
  on both operating systems.
- **Coming next:** a responsive GPU interface, native CLAP and VST3 plugin
  inserts, native PipeWire virtual devices, drift-free multi-device clocking,
  and a signed Windows virtual audio driver. See the
  [roadmap](docs/planning/roadmap.md).

## Quick start

```sh
cargo build --release
./target/release/ovra devices
./target/release/ovra init scene.toml
./target/release/ovra run scene.toml
```

Platform requirements are in [docs/development/building.md](docs/development/building.md).

## Documentation

Start with the [documentation index](docs/README.md): product vision,
architecture, decision records, research, and the roadmap.

## License

[MIT](LICENSE)

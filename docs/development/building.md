# Building Ovra

## Requirements

| Platform | Requirements |
|---|---|
| All | Current stable Rust (`rustup`) |
| Windows | Visual Studio 2022 Build Tools with the "Desktop development with C++" workload (MSVC target) |
| Linux | `pkg-config`, `libasound2-dev`, `libpipewire-0.3-dev`, `libclang-dev` |

### Windows setup

```powershell
winget install --id Rustlang.Rustup -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

The GNU target (`x86_64-pc-windows-gnu`) is not supported: the `windows`
crates require MinGW binutils, and ASIO and VST3 require MSVC.

### Linux setup (Debian, Ubuntu)

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
sudo apt install pkg-config libasound2-dev libpipewire-0.3-dev clang libclang-dev libxkbcommon-dev libwayland-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev
```

## Build, test, run

```sh
cargo build --release
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --all --check

./target/release/ovra-app              # open the desktop mixer
./target/release/ovra devices          # list audio devices
./target/release/ovra init scene.toml  # write the default scene
./target/release/ovra check scene.toml # validate a scene
./target/release/ovra run scene.toml   # run with live meters
```

While `ovra run` is active, type `m <strip-id>` to toggle a strip mute,
`o <bus-id>` to open or close a bus, and `q` to quit.

## Release profile

`lto = "thin"`, `codegen-units = 1`, `panic = "abort"` (a panic on the audio
thread must never unwind across FFI into a driver or plugin).

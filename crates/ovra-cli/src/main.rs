//! `ovra`: command-line front end for the Ovra engine.

mod latency;

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use ovra_control::{BusIndex, Command, StripIndex};
use ovra_engine::DeviceDirection;
use ovra_scene::Scene;

#[derive(Parser)]
#[command(name = "ovra", version, about = "Real-time audio mixing console")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List audio devices.
    Devices,
    /// Write the default scene to a file.
    Init {
        /// Destination path.
        #[arg(default_value = "scene.toml")]
        path: PathBuf,
    },
    /// Validate a scene file.
    Check { path: PathBuf },
    /// Run the engine with a scene and show live meters.
    Run {
        /// Scene file. The default console is used when omitted.
        path: Option<PathBuf>,
    },
    /// Import a Voicemeeter Banana settings file into an Ovra scene.
    ImportVm {
        /// Voicemeeter settings XML.
        xml: PathBuf,
        /// Output scene file (default: the XML name with a .toml extension).
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Measure round-trip latency through an audio loopback.
    Latency {
        /// Output device (name or part of it) that plays the test signal.
        #[arg(long)]
        output: String,
        /// Input device (name or part of it) that records it.
        #[arg(long)]
        input: String,
        /// Number of measurement runs.
        #[arg(long, default_value_t = 5)]
        runs: usize,
        /// Force a sample rate on both devices (default: device defaults).
        #[arg(long)]
        rate: Option<u32>,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Cmd::Devices => devices(),
        Cmd::Init { path } => {
            Scene::default_console().save(&path)?;
            println!("Wrote {}", path.display());
            Ok(())
        }
        Cmd::Check { path } => {
            let scene = Scene::load(&path)?;
            println!(
                "{}: valid ({} strips, {} buses)",
                path.display(),
                scene.strips.len(),
                scene.buses.len()
            );
            Ok(())
        }
        Cmd::Run { path } => run(path),
        Cmd::ImportVm { xml, output } => import_vm(&xml, output),
        Cmd::Latency {
            output,
            input,
            runs,
            rate,
        } => latency::run(&output, &input, runs.max(1), rate),
    }
}

fn devices() -> Result<()> {
    let list = ovra_engine::list_devices()?;
    for dir in [DeviceDirection::Input, DeviceDirection::Output] {
        println!(
            "{}",
            if dir == DeviceDirection::Input {
                "Inputs"
            } else {
                "Outputs"
            }
        );
        for d in list.iter().filter(|d| d.direction == dir) {
            println!(
                "  {} {:<48} {:>2} ch  {:>6} Hz",
                if d.is_default { "*" } else { " " },
                d.name,
                d.channels,
                d.sample_rate
            );
        }
    }
    Ok(())
}

fn meter_bar(peak: f32, width: usize) -> String {
    let db = ovra_dsp::gain_to_db(peak).max(-60.0);
    let filled = (((db + 60.0) / 60.0) * width as f32).round() as usize;
    format!("{}{}", "#".repeat(filled), ".".repeat(width - filled))
}

fn run(path: Option<PathBuf>) -> Result<()> {
    let scene = match &path {
        Some(p) => Scene::load(p).with_context(|| format!("loading {}", p.display()))?,
        None => Scene::default_console(),
    };
    let mut engine = ovra_engine::start(&scene)?;
    println!("Engine running at {} Hz", engine.sample_rate());
    for a in engine.attachments() {
        println!("  {a}");
    }
    println!("Commands: m <strip> (toggle mute), o <bus> (open/close bus), q (quit)\n");

    let (line_tx, line_rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line_tx.send(line).is_err() {
                break;
            }
        }
    });

    let mut strip_mute: Vec<bool> = scene.strips.iter().map(|s| s.mute).collect();
    let mut bus_mute: Vec<bool> = scene.buses.iter().map(|b| b.mute || b.privacy).collect();

    loop {
        for e in engine.poll_events() {
            println!("\n[event] {e:?}");
        }
        if let Ok(line) = line_rx.try_recv() {
            let mut parts = line.split_whitespace();
            match (parts.next(), parts.next()) {
                (Some("q"), _) => break,
                (Some("m"), Some(id)) => match scene.strip_index(id) {
                    Some(i) => {
                        strip_mute[i] = !strip_mute[i];
                        engine.send(Command::SetStripMute {
                            strip: StripIndex(i as u16),
                            mute: strip_mute[i],
                        });
                    }
                    None => println!("\nunknown strip {id}"),
                },
                (Some("o"), Some(id)) => match scene.bus_index(id) {
                    Some(i) => {
                        bus_mute[i] = !bus_mute[i];
                        engine.send(Command::SetBusMute {
                            bus: BusIndex(i as u16),
                            mute: bus_mute[i],
                        });
                    }
                    None => println!("\nunknown bus {id}"),
                },
                _ => {}
            }
        }

        let meters = engine.meters();
        let mut line = String::new();
        for (i, s) in scene.strips.iter().enumerate() {
            let p = meters.strips[i].read().peak[0];
            line.push_str(&format!("{} {} ", s.id, meter_bar(p, 8)));
        }
        line.push_str("| ");
        for (i, b) in scene.buses.iter().enumerate() {
            let p = meters.buses[i].read().peak[0];
            let lock = if bus_mute[i] { "x" } else { " " };
            line.push_str(&format!("{}{} {} ", b.id, lock, meter_bar(p, 6)));
        }
        let st = engine.stats();
        line.push_str(&format!(
            "| cb {} ur {}",
            st.callbacks.load(Ordering::Relaxed),
            st.underruns.load(Ordering::Relaxed)
        ));
        print!("\r{line}");
        std::io::stdout().flush().ok();
        std::thread::sleep(Duration::from_millis(50));
    }
    println!();
    Ok(())
}

fn import_vm(xml: &std::path::Path, output: Option<PathBuf>) -> Result<()> {
    let bytes = std::fs::read(xml).with_context(|| format!("reading {}", xml.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let report = ovra_scene::import::voicemeeter::from_voicemeeter_xml(&text)
        .with_context(|| format!("importing {}", xml.display()))?;
    let out = output.unwrap_or_else(|| xml.with_extension("toml"));
    report.scene.save(&out)?;
    println!(
        "Imported {} strips and {} buses into {}",
        report.scene.strips.len(),
        report.scene.buses.len(),
        out.display()
    );
    if !report.notes.is_empty() {
        println!("Notes:");
        for n in &report.notes {
            println!("  - {n}");
        }
    }
    Ok(())
}

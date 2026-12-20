//! PipeWire backend: one `pw_stream` per virtual device, all owned by a
//! dedicated main-loop thread.
//!
//! The control side talks to the loop through a `pw::channel`. Audio moves in
//! the stream `process` callback (RT_PROCESS: PipeWire's data thread), which
//! only touches the `rtrb` ring and atomics: no allocation, no locks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;

use pipewire as pw;
use pw::properties::PropertiesBox;
use pw::spa;
use pw::spa::pod::Pod;
use pw::stream::{StreamFlags, StreamListener, StreamRc, StreamState};

use crate::error::{VdevError, VdevResult};
use crate::spec::{node_properties, DevicePort, DeviceStats, VirtualDeviceSpec, VirtualKind};

const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
const BYTES_PER_FRAME: usize = 8;

enum Cmd {
    Create {
        spec: VirtualDeviceSpec,
        port: DevicePort,
        reply: mpsc::Sender<VdevResult<Arc<DeviceStats>>>,
    },
    Remove {
        id: String,
        reply: mpsc::Sender<VdevResult<()>>,
    },
    Rename {
        id: String,
        name: String,
        reply: mpsc::Sender<VdevResult<()>>,
    },
    Quit,
}

/// Handle to the PipeWire thread.
pub struct Backend {
    tx: pw::channel::Sender<Cmd>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Backend")
            .field("running", &self.thread.is_some())
            .finish()
    }
}

impl Backend {
    pub fn new() -> VdevResult<Self> {
        let (tx, rx) = pw::channel::channel::<Cmd>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let thread = std::thread::Builder::new()
            .name("ovra-pipewire".into())
            .spawn(move || run_loop(rx, ready_tx))
            .map_err(|e| VdevError::Backend(e.to_string()))?;
        match ready_rx.recv_timeout(REPLY_TIMEOUT) {
            Ok(Ok(())) => Ok(Self {
                tx,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(VdevError::Backend(e))
            }
            Err(_) => Err(VdevError::Backend(
                "timed out connecting to PipeWire".into(),
            )),
        }
    }

    fn request<T>(&self, make: impl FnOnce(mpsc::Sender<VdevResult<T>>) -> Cmd) -> VdevResult<T> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(make(reply_tx))
            .map_err(|_| VdevError::Backend("PipeWire thread is not running".into()))?;
        reply_rx
            .recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| VdevError::Backend("PipeWire thread did not answer".into()))?
    }

    pub fn create(
        &mut self,
        spec: VirtualDeviceSpec,
        port: DevicePort,
    ) -> VdevResult<Arc<DeviceStats>> {
        self.request(|reply| Cmd::Create { spec, port, reply })
    }

    pub fn remove(&mut self, id: &str) -> VdevResult<()> {
        self.request(|reply| Cmd::Remove {
            id: id.to_owned(),
            reply,
        })
    }

    pub fn rename(&mut self, id: &str, name: &str) -> VdevResult<()> {
        self.request(|reply| Cmd::Rename {
            id: id.to_owned(),
            name: name.to_owned(),
            reply,
        })
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// State owned by the real-time callback.
struct Rt {
    port: DevicePort,
    stats: Arc<DeviceStats>,
}

struct Device {
    // Field order matters: the listener must drop before the stream.
    _listener: StreamListener<Rt>,
    stream: StreamRc,
}

fn run_loop(rx: pw::channel::Receiver<Cmd>, ready: mpsc::Sender<Result<(), String>>) {
    pw::init();
    let setup = || -> Result<_, pw::Error> {
        let mainloop = pw::main_loop::MainLoopRc::new(None)?;
        let context = pw::context::ContextRc::new(&mainloop, None)?;
        let core = context.connect_rc(None)?;
        Ok((mainloop, context, core))
    };
    let (mainloop, _context, core) = match setup() {
        Ok(v) => v,
        Err(e) => {
            let _ = ready.send(Err(e.to_string()));
            return;
        }
    };

    let devices: Rc<RefCell<HashMap<String, Device>>> = Rc::default();

    let quit_loop = mainloop.clone();
    let _core_listener = core
        .add_listener_local()
        .error(move |id, _seq, _res, _msg| {
            // Id 0 is the core proxy itself: the connection is gone.
            if id == 0 {
                quit_loop.quit();
            }
        })
        .register();

    let handler_devices = devices.clone();
    let handler_core = core.clone();
    let quit_loop = mainloop.clone();
    let _attached = rx.attach(mainloop.loop_(), move |cmd| match cmd {
        Cmd::Create { spec, port, reply } => {
            let _ = reply.send(create_device(&handler_core, &handler_devices, spec, port));
        }
        Cmd::Remove { id, reply } => {
            let result = match handler_devices.borrow_mut().remove(&id) {
                Some(dev) => {
                    let _ = dev.stream.disconnect();
                    Ok(())
                }
                None => Err(VdevError::NotFound(id)),
            };
            let _ = reply.send(result);
        }
        Cmd::Rename { id, name, reply } => {
            let result = match handler_devices.borrow().get(&id) {
                Some(dev) => rename_device(&dev.stream, &name),
                None => Err(VdevError::NotFound(id)),
            };
            let _ = reply.send(result);
        }
        Cmd::Quit => quit_loop.quit(),
    });

    let _ = ready.send(Ok(()));
    mainloop.run();

    // Tear down streams before the core goes away.
    for (_, dev) in devices.borrow_mut().drain() {
        let _ = dev.stream.disconnect();
    }
}

fn build_format(spec: &VirtualDeviceSpec) -> VdevResult<Vec<u8>> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(spec.sample_rate);
    info.set_channels(spec.channels);
    let mut position = [0; spa::param::audio::MAX_CHANNELS];
    position[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
    position[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
    info.set_position(position);
    let obj = spa::pod::Value::Object(spa::pod::Object {
        type_: spa::sys::SPA_TYPE_OBJECT_Format,
        id: spa::sys::SPA_PARAM_EnumFormat,
        properties: info.into(),
    });
    spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &obj)
        .map(|(cursor, _)| cursor.into_inner())
        .map_err(|e| VdevError::Backend(format!("format pod: {e:?}")))
}

fn create_device(
    core: &pw::core::CoreRc,
    devices: &Rc<RefCell<HashMap<String, Device>>>,
    spec: VirtualDeviceSpec,
    port: DevicePort,
) -> VdevResult<Arc<DeviceStats>> {
    if devices.borrow().contains_key(&spec.id) {
        return Err(VdevError::Duplicate(spec.id));
    }
    let mut props = PropertiesBox::new();
    for (k, v) in node_properties(&spec) {
        props.insert(k, v);
    }
    let stream = StreamRc::new(core.clone(), &spec.node_name(), props)
        .map_err(|e| VdevError::Backend(e.to_string()))?;

    let stats = Arc::new(DeviceStats::default());
    let rt = Rt {
        port,
        stats: stats.clone(),
    };
    let listener = stream
        .add_local_listener_with_user_data(rt)
        .state_changed(|_, rt, _old, new| {
            rt.stats
                .streaming
                .store(matches!(new, StreamState::Streaming), Ordering::Relaxed);
        })
        .process(process)
        .register()
        .map_err(|e| VdevError::Backend(e.to_string()))?;

    let bytes = build_format(&spec)?;
    let pod =
        Pod::from_bytes(&bytes).ok_or_else(|| VdevError::Backend("invalid format pod".into()))?;
    let direction = match spec.kind {
        VirtualKind::Sink => spa::utils::Direction::Input,
        VirtualKind::Source => spa::utils::Direction::Output,
    };
    stream
        .connect(
            direction,
            None,
            StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS,
            &mut [pod],
        )
        .map_err(|e| VdevError::Backend(e.to_string()))?;

    devices.borrow_mut().insert(
        spec.id,
        Device {
            _listener: listener,
            stream,
        },
    );
    Ok(stats)
}

fn rename_device(stream: &StreamRc, name: &str) -> VdevResult<()> {
    let mut props = PropertiesBox::new();
    props.insert("node.description", name);
    props.insert("node.nick", name);
    let raw = props.dict().as_raw_ptr();
    // SAFETY: `stream` owns a live pw_stream, `raw` points at a spa_dict that
    // outlives the call, and pw_stream_update_properties copies the entries.
    let res = unsafe { pw::sys::pw_stream_update_properties(stream.as_raw_ptr(), raw) };
    if res < 0 {
        let msg = CString::new(format!("update_properties returned {res}")).unwrap_or_default();
        return Err(VdevError::Backend(msg.to_string_lossy().into_owned()));
    }
    Ok(())
}

/// Real-time callback. Must not allocate or block.
fn process(stream: &pw::stream::Stream, rt: &mut Rt) {
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return;
    };
    let requested = buffer.requested() as usize;
    let datas = buffer.datas_mut();
    let Some(data) = datas.first_mut() else {
        return;
    };
    match &mut rt.port {
        DevicePort::Sink(producer) => {
            let (offset, size) = {
                let chunk = data.chunk();
                (chunk.offset() as usize, chunk.size() as usize)
            };
            let Some(bytes) = data.data() else {
                return;
            };
            let end = (offset + size).min(bytes.len());
            let bytes = &bytes[offset.min(end)..end];
            let frames = bytes.len() / BYTES_PER_FRAME;
            let samples = frames * 2;
            let take = samples.min(producer.slots()) & !1;
            if let Ok(chunk) = producer.write_chunk_uninit(take) {
                chunk.fill_from_iter(
                    bytes
                        .chunks_exact(4)
                        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                );
            }
            rt.stats
                .frames
                .fetch_add((take / 2) as u64, Ordering::Relaxed);
            if take < samples {
                rt.stats
                    .xruns
                    .fetch_add((samples - take) as u64, Ordering::Relaxed);
            }
        }
        DevicePort::Source(consumer) => {
            let frames = {
                let Some(bytes) = data.data() else {
                    return;
                };
                let max = bytes.len() / BYTES_PER_FRAME;
                let frames = if requested > 0 {
                    requested.min(max)
                } else {
                    max
                };
                let wanted = frames * 2;
                let got = consumer.slots().min(wanted) & !1;
                let mut written = 0usize;
                if let Ok(chunk) = consumer.read_chunk(got) {
                    let (a, b) = chunk.as_slices();
                    for s in a.iter().chain(b.iter()) {
                        bytes[written * 4..written * 4 + 4].copy_from_slice(&s.to_le_bytes());
                        written += 1;
                    }
                    chunk.commit_all();
                }
                if written < wanted {
                    bytes[written * 4..wanted * 4].fill(0);
                    rt.stats.xruns.fetch_add(1, Ordering::Relaxed);
                }
                rt.stats.frames.fetch_add(frames as u64, Ordering::Relaxed);
                frames
            };
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = BYTES_PER_FRAME as i32;
            *chunk.size_mut() = (frames * BYTES_PER_FRAME) as u32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{device_ring, EngineEnd};

    /// Needs a running PipeWire daemon: `cargo test -- --ignored`.
    #[test]
    #[ignore = "requires a PipeWire daemon"]
    fn create_rename_remove_roundtrip() {
        let mut dev = crate::VirtualDevices::new().expect("connect to pipewire");
        let (port, end) = device_ring(VirtualKind::Source, 4096);
        let spec = VirtualDeviceSpec::stereo("test-src", "Ovra Test Mic", VirtualKind::Source);
        let handle = dev.create(spec.clone(), port).expect("create");
        assert_eq!(handle.id(), "test-src");
        let (port2, _end2) = device_ring(VirtualKind::Source, 16);
        assert!(matches!(
            dev.create(spec, port2),
            Err(VdevError::Duplicate(_))
        ));
        if let EngineEnd::SourceWriter(mut w) = end {
            for _ in 0..512 {
                let _ = w.push(0.0);
            }
        }
        dev.rename("test-src", "Ovra Renamed").expect("rename");
        dev.remove("test-src").expect("remove");
        assert!(matches!(
            dev.remove("test-src"),
            Err(VdevError::NotFound(_))
        ));
    }
}

//! A tiny CLAP gain plugin used as a test fixture.
//!
//! It exposes one parameter (id 7, range 0..=2, default 1), saves its gain as
//! state, and reports 5 samples of latency. This file is used both in-process
//! by the integration tests and, compiled as a `cdylib`, for real `dlopen`
//! tests (see `docs` of the crate for the recipe).

use clack_extensions::latency::{PluginLatency, PluginLatencyImpl};
use clack_extensions::params::{
    ParamDisplayWriter, ParamInfo, ParamInfoFlags, ParamInfoWriter, PluginAudioProcessorParams,
    PluginMainThreadParams, PluginParams,
};
use clack_extensions::state::{PluginState, PluginStateImpl};
use clack_plugin::events::spaces::CoreEventSpace;
use clack_plugin::prelude::*;
use clack_plugin::stream::{InputStream, OutputStream};
use std::ffi::CStr;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};

pub const GAIN_PLUGIN_ID: &str = "dev.ovra.test.gain";
pub const GAIN_PARAM_ID: u32 = 7;
pub const GAIN_LATENCY: u32 = 5;

pub struct GainPlugin;

pub struct GainShared {
    gain: AtomicU32,
}

impl GainShared {
    fn get(&self) -> f32 {
        f32::from_bits(self.gain.load(Ordering::Relaxed))
    }
    fn set(&self, v: f32) {
        self.gain.store(v.to_bits(), Ordering::Relaxed);
    }
}

impl PluginShared<'_> for GainShared {}

pub struct GainMain<'a> {
    shared: &'a GainShared,
}

impl<'a> PluginMainThread<'a, GainShared> for GainMain<'a> {}

pub struct GainAudio<'a> {
    shared: &'a GainShared,
}

impl Plugin for GainPlugin {
    type AudioProcessor<'a> = GainAudio<'a>;
    type Shared<'a> = GainShared;
    type MainThread<'a> = GainMain<'a>;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&GainShared>) {
        builder
            .register::<PluginParams>()
            .register::<PluginState>()
            .register::<PluginLatency>();
    }
}

impl DefaultPluginFactory for GainPlugin {
    fn get_descriptor() -> PluginDescriptor {
        use clack_plugin::plugin::features::*;
        PluginDescriptor::new(GAIN_PLUGIN_ID, "Ovra Test Gain")
            .with_vendor("Ovra")
            .with_version("0.0.1")
            .with_features([AUDIO_EFFECT, STEREO, UTILITY])
    }

    fn new_shared(_host: HostSharedHandle<'_>) -> Result<GainShared, PluginError> {
        Ok(GainShared {
            gain: AtomicU32::new(1.0f32.to_bits()),
        })
    }

    fn new_main_thread<'a>(
        _host: HostMainThreadHandle<'a>,
        shared: &'a GainShared,
    ) -> Result<GainMain<'a>, PluginError> {
        Ok(GainMain { shared })
    }
}

impl<'a> PluginAudioProcessor<'a, GainShared, GainMain<'a>> for GainAudio<'a> {
    fn activate(
        _host: HostAudioProcessorHandle<'a>,
        _main_thread: &GainMain<'a>,
        shared: &'a GainShared,
        _config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        Ok(Self { shared })
    }

    fn process(
        &mut self,
        _process: Process,
        mut audio: Audio,
        events: Events,
    ) -> Result<ProcessStatus, PluginError> {
        for event in events.input {
            if let Some(CoreEventSpace::ParamValue(p)) = event.as_core_event() {
                if p.param_id().map(|i| i.get()) == Some(GAIN_PARAM_ID) {
                    self.shared.set(p.value() as f32);
                }
            }
        }
        let gain = self.shared.get();
        for mut pair in &mut audio {
            let Some(channels) = pair.channels()?.into_f32() else {
                continue;
            };
            for channel in channels {
                match channel {
                    ChannelPair::InputOnly(_) => {}
                    ChannelPair::OutputOnly(out) => out.fill(0.0),
                    ChannelPair::InputOutput(i, o) => {
                        for (i, o) in i.iter().zip(o) {
                            *o = i * gain;
                        }
                    }
                    ChannelPair::InPlace(b) => b.iter_mut().for_each(|s| *s *= gain),
                }
            }
        }
        Ok(ProcessStatus::Continue)
    }
}

impl PluginMainThreadParams for GainMain<'_> {
    fn count(&self) -> u32 {
        1
    }

    fn get_info(&self, index: u32, info: &mut ParamInfoWriter) {
        if index == 0 {
            info.set(&ParamInfo {
                id: ClapId::new(GAIN_PARAM_ID),
                flags: ParamInfoFlags::IS_AUTOMATABLE,
                cookie: Default::default(),
                name: b"Gain",
                module: b"",
                min_value: 0.0,
                max_value: 2.0,
                default_value: 1.0,
            });
        }
    }

    fn get_value(&self, id: ClapId) -> Option<f64> {
        (id.get() == GAIN_PARAM_ID).then(|| self.shared.get() as f64)
    }

    fn value_to_text(
        &self,
        _id: ClapId,
        value: f64,
        writer: &mut ParamDisplayWriter,
    ) -> core::fmt::Result {
        use core::fmt::Write;
        write!(writer, "{value:.2}")
    }

    fn text_to_value(&self, _id: ClapId, text: &CStr) -> Option<f64> {
        text.to_str().ok()?.parse().ok()
    }

    fn flush(&self, _input: &InputEvents, _output: &mut OutputEvents) {}
}

impl PluginStateImpl for GainMain<'_> {
    fn save(&self, output: &mut OutputStream) -> Result<(), PluginError> {
        output
            .write_all(&self.shared.get().to_le_bytes())
            .map_err(|_| PluginError::Message("write failed"))
    }

    fn load(&self, input: &mut InputStream) -> Result<(), PluginError> {
        let mut b = [0u8; 4];
        input
            .read_exact(&mut b)
            .map_err(|_| PluginError::Message("read failed"))?;
        self.shared.set(f32::from_le_bytes(b));
        Ok(())
    }
}

impl PluginLatencyImpl for GainMain<'_> {
    fn get(&self) -> u32 {
        GAIN_LATENCY
    }
}

impl PluginAudioProcessorParams for GainAudio<'_> {
    fn flush(&mut self, input: &InputEvents, _output: &mut OutputEvents) {
        for event in input {
            if let Some(CoreEventSpace::ParamValue(p)) = event.as_core_event() {
                if p.param_id().map(|i| i.get()) == Some(GAIN_PARAM_ID) {
                    self.shared.set(p.value() as f32);
                }
            }
        }
    }
}

//! VoiceProcessingIO applies system ducking to other audio on supported
//! macOS output routes. The input bus must stay disabled, even when unmuted.
//! Haven's existing microphone and private preview paths are independent.
use crate::voice::{
    audio::{self, Controls, RATE},
    devices::Pulse,
};
use coreaudio::audio_unit::{
    audio_format::LinearPcmFlags,
    macos_helpers::get_device_id_from_name,
    render_callback::{self, data},
    AudioUnit, Element, IOType, SampleFormat, Scope, StreamFormat,
};
use std::sync::Arc;

const CURRENT_DEVICE: u32 = 2000;
const ENABLE_IO: u32 = 2003;
const OTHER_AUDIO_DUCKING: u32 = 2108;

/// AUVoiceIOOtherAudioDuckingConfiguration, AudioUnitProperties.h (macOS 14).
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Ducking {
    advanced: u8,
    padding: [u8; 3],
    level: u32,
}
impl Ducking {
    fn new(percent: u8) -> Self {
        Self {
            advanced: 1,
            padding: [0; 3],
            level: match percent {
                0..=34 => 10,
                35..=65 => 20,
                _ => 30,
            },
        }
    }
}
pub(in crate::voice) fn output(
    controls: Arc<Controls>,
    pulse: Arc<Pulse>,
    name: &str,
    percent: u8,
) -> Option<AudioUnit> {
    let id = get_device_id_from_name(name, false)?;
    let mut unit = AudioUnit::new(IOType::VoiceProcessingIO).ok()?;
    unit.uninitialize().ok()?;
    let input_disabled = |unit: &AudioUnit| {
        unit.get_property::<u32>(ENABLE_IO, Scope::Input, Element::Input)
            .ok()
            == Some(0)
    };
    if !input_disabled(&unit) {
        unit.set_property(ENABLE_IO, Scope::Input, Element::Input, Some(&0_u32))
            .ok()?;
    }
    let routed = |unit: &AudioUnit| {
        unit.get_property::<u32>(CURRENT_DEVICE, Scope::Global, Element::Output)
            .ok()
            == Some(id)
    };
    if !routed(&unit) {
        unit.set_property(CURRENT_DEVICE, Scope::Global, Element::Output, Some(&id))
            .ok()?;
    }
    let config = Ducking::new(percent);
    unit.set_property(
        OTHER_AUDIO_DUCKING,
        Scope::Global,
        Element::Output,
        Some(&config),
    )
    .ok()?;
    unit.set_stream_format(
        StreamFormat {
            sample_rate: f64::from(RATE),
            sample_format: SampleFormat::F32,
            flags: LinearPcmFlags::IS_FLOAT | LinearPcmFlags::IS_PACKED,
            channels: 1,
        },
        Scope::Input,
        Element::Output,
    )
    .ok()?;
    unit.set_render_callback(move |args: render_callback::Args<data::Interleaved<f32>>| {
        audio::render_output(&controls, Some(&pulse), args.data.buffer, 1, RATE);
        Ok(())
    })
    .ok()?;
    unit.initialize().ok()?;
    if !input_disabled(&unit) || !routed(&unit) {
        return None;
    }
    let applied = unit
        .get_property::<Ducking>(OTHER_AUDIO_DUCKING, Scope::Global, Element::Output)
        .ok()?;
    if applied.advanced == 0 || applied.level != config.level {
        return None;
    }
    unit.start().ok()?;
    Some(unit)
}

#[test]
fn native_ducking_uses_advanced_mode_and_only_supported_levels() {
    assert_eq!(std::mem::size_of::<Ducking>(), 8);
    for (percent, level) in [(10, 10), (20, 10), (50, 20), (80, 30), (90, 30)] {
        let config = Ducking::new(percent);
        assert_eq!((config.advanced, config.level), (1, level));
    }
}

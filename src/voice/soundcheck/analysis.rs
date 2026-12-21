use super::{Block, Controls, Preview, EXCERPT_SECS, FRAME, FRAMES, HZ, PREVIEW_SECS, RATE, STEPS};
use crate::voice::process::{Input, Processor, Suppression};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

// Both buttons play the same passages in the same order. Run the full take
// through the processor to preserve the gate, adaptive floor and model state.
fn preview(blocks: &[Block], input: Input, stop: &AtomicBool) -> Result<(Preview, bool), String> {
    let mut chain = Processor::default();
    let controls = Controls::default();
    *controls.input.lock().unwrap() = input;
    let failed = || "Couldn’t prepare a local Opus preview.".to_owned();
    let mut encoder = crate::voice::call_encoder().map_err(|_| failed())?;
    encoder
        .set_bitrate(opus::Bitrate::Bits(48_000))
        .map_err(|_| failed())?;
    let mut decoder = opus::Decoder::new(RATE, opus::Channels::Mono).map_err(|_| failed())?;
    let mut out = Zeroizing::new(Vec::with_capacity(PREVIEW_SECS * RATE as usize));
    let mut decoded = [0.; FRAME];
    let mut encoded = [0; 1500];
    let mut soft = 0;
    let mut missed = 0;
    let room = percentile(&blocks[window(1)].iter().map(level).collect::<Vec<_>>(), 80);
    for (i, mut block) in blocks.iter().copied().enumerate() {
        if stop.load(Relaxed) {
            return Err("Soundcheck cancelled.".into());
        }
        let quiet_word = window(5).contains(&i) && level(&block) > (room + 7.).max(-64.);
        chain.render(&mut block, &controls, true);
        if quiet_word {
            soft += 1;
            missed += usize::from(!controls.gate_open.load(Relaxed));
        }
        // Include two seconds of each passage from normal speech onwards.
        if !(2..STEPS.len()).any(|step| {
            let start = window(step).start;
            (start..start + EXCERPT_SECS * HZ).contains(&i)
        }) {
            continue;
        }
        let n = encoder
            .encode_float(&block, &mut encoded)
            .map_err(|_| failed())?;
        let n = decoder
            .decode_float(&encoded[..n], &mut decoded, false)
            .map_err(|_| failed())?;
        out.extend_from_slice(&decoded[..n]);
    }
    // These passages are not adjacent in the recording. Fade each edge
    // over 10 ms to avoid clicks at the cuts and at start/stop.
    let ramp = RATE as usize / 100;
    for clip in out.as_chunks_mut::<{ EXCERPT_SECS * RATE as usize }>().0 {
        let last = clip.len() - 1;
        for n in 0..ramp {
            let scale = n as f32 / ramp as f32;
            clip[n] *= scale;
            clip[last - n] *= scale;
        }
    }
    Ok((out.into(), !input.push && soft >= 10 && missed * 5 >= soft))
}

/// The only fields Soundcheck may change. In particular, push-to-talk,
/// effects, automatic levelling and all mute controls stay with the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tuning {
    pub gain: u32,
    pub suppression: Suppression,
    pub automatic: bool,
    pub threshold: i32,
}
impl From<Input> for Tuning {
    fn from(input: Input) -> Self {
        let Input {
            gain,
            suppression,
            automatic,
            threshold,
            ..
        } = input;
        Self {
            gain,
            suppression,
            automatic,
            threshold,
        }
    }
}
impl Tuning {
    pub fn apply(self, input: &mut Input) {
        input.gain = self.gain.min(250);
        input.suppression = self.suppression;
        input.automatic = self.automatic;
        input.threshold = self.threshold.clamp(-80, -12);
    }
}

pub struct Report {
    pub name: String,
    pub proposed: Tuning,
    pub room_db: i32,
    pub speech_db: i32,
    pub peak_db: i32,
    pub clipping: bool,
    pub keyboard: bool,
    pub soft_at_risk: bool,
    pub still_at_risk: bool,
    pub previews: [Preview; 2],
}

fn db(amplitude: f32) -> f32 {
    (20. * amplitude.max(0.00001).log10()).clamp(-90., 0.)
}
pub(super) fn level(frame: &Block) -> f32 {
    db((frame.iter().map(|v| v * v).sum::<f32>() / FRAME as f32).sqrt())
}

// Give people time to react to each new prompt. Percentiles keep a single
// cough or tap from turning into a high room floor or an unusable threshold.
fn window(step: usize) -> std::ops::Range<usize> {
    STEPS[step - 1].end * HZ + 30..STEPS[step].end * HZ - 5
}
fn percentile(data: &[f32], percent: usize) -> f32 {
    let mut sorted = data.to_vec();
    let i = (sorted.len() - 1) * percent / 100;
    *sorted.select_nth_unstable_by(i, f32::total_cmp).1
}

struct Readings {
    room: f32,
    speech: f32,
    keys: f32,
    typing: f32,
    soft: f32,
}
impl Readings {
    fn from_levels(levels: &[f32]) -> Self {
        Self {
            room: percentile(&levels[window(1)], 80),
            speech: percentile(&levels[window(2)], 75),
            keys: percentile(&levels[window(3)], 90),
            typing: percentile(&levels[window(4)], 75),
            soft: percentile(&levels[window(5)], 75),
        }
    }
    fn clear(&self) -> bool {
        self.speech > -62. && self.speech >= self.room + 8.
    }
    fn keyboard(&self) -> bool {
        self.keys >= self.room + 6. && self.keys >= self.speech - 20.
    }
    fn suppression(&self, current: Suppression) -> Suppression {
        if self.speech - self.room < 18. || self.keyboard() && self.keys > self.speech - 12. {
            Suppression::Strong
        } else if self.keyboard() || self.speech - self.room < 32. {
            Suppression::Balanced
        } else if current == Suppression::Off {
            Suppression::Off
        } else {
            Suppression::Balanced
        }
    }
}

// Measure in the same domain as the real voice activity gate, after noise
// removal and the rumble filter. A raw room reading alone would set the
// gate far too high for a denoised microphone.
fn filtered(blocks: &[Block], input: Input, stop: &AtomicBool) -> Result<(Readings, f32), String> {
    let ctrl = Controls::default();
    *ctrl.input.lock().unwrap() = Input {
        gain: 100,
        auto_level: false,
        push: true,
        effect: Default::default(),
        ..input
    };
    let mut processor = Processor::default();
    let mut levels = Vec::with_capacity(blocks.len());
    let mut peak = 0_f32;
    for (i, mut block) in blocks.iter().copied().enumerate() {
        if stop.load(Relaxed) {
            return Err("Soundcheck cancelled.".into());
        }
        processor.render(&mut block, &ctrl, true);
        levels.push(level(&block));
        if i >= window(2).start {
            peak = block.iter().fold(peak, |m, v| m.max(v.abs()));
        }
    }
    Ok((Readings::from_levels(&levels), peak))
}

fn recommend(input: Input, measured: &Readings, peak: f32, clipped: bool) -> Tuning {
    // Aim for normal speech around -21 dBFS, leaving headroom for the
    // loud passage. Never boost a signal which already clipped at capture.
    let desired = 10_f32.powf((-21. - measured.speech) / 20.);
    let limit = (0.89 / peak.max(0.001)).min(if clipped { 1. } else { 2.5 });
    let gain = (desired.min(limit) * 20.).round().clamp(3., 50.) as u32 * 5;
    let mut proposed = Tuning {
        gain,
        ..input.into()
    };
    if !input.push {
        let quiet = if measured.soft > measured.room + 6. {
            measured.soft.min(measured.speech)
        } else {
            measured.speech - 12.
        };
        let floor = (measured.room + 9.).max(measured.keys + 3.);
        // Give quiet syllables precedence over suppressing every key tap.
        let voice = quiet.min(if measured.typing > measured.room + 8. {
            measured.typing
        } else {
            quiet
        });
        let target = floor.min(voice - 7.).max(measured.room + 3.);
        let offset = 20. * (gain as f32 / 100.).log10();
        proposed.automatic = false;
        proposed.threshold = (target + offset).round().clamp(-68., -24.) as i32;
    }
    proposed
}

pub(super) fn analyse(
    samples: &[Block],
    mut input: Input,
    name: String,
    stop: &AtomicBool,
) -> Result<Report, String> {
    if samples.len() != FRAMES {
        return Err("The mic test didn’t finish. Try again.".into());
    }
    let levels: Vec<_> = samples.iter().map(level).collect();
    let raw = Readings::from_levels(&levels);
    if !raw.clear() {
        return Err("We couldn’t separate your voice from the room. Check the selected mic, stay quiet for the first step and speak closer to it.".into());
    }
    let mut peak = 0_f32;
    let mut clipped = 0;
    for v in samples[window(2).start..].iter().flatten() {
        peak = peak.max(v.abs());
        clipped += usize::from(v.abs() >= 0.999);
    }
    let clipping = clipped >= 3;
    // Bypass session-only effects on both sides so they cannot disguise
    // clipping, or colour one take differently from the other.
    input.effect = Default::default();
    let mut candidate = input;
    candidate.suppression = raw.suppression(input.suppression);
    let (mut measured, mut processed_peak) = filtered(samples, candidate, stop)?;
    while candidate.suppression != Suppression::Off
        && (!measured.clear()
            || measured.speech < raw.speech - 12.
            || (raw.soft > raw.room + 8. && measured.soft < raw.soft - 15.)
            || (raw.typing > raw.room + 8. && measured.typing < raw.typing - 15.))
    {
        // A strong filter may remove a quiet voice along with the noise.
        candidate.suppression = if candidate.suppression == Suppression::Strong {
            Suppression::Balanced
        } else {
            Suppression::Off
        };
        (measured, processed_peak) = filtered(samples, candidate, stop)?;
    }
    if !measured.clear() {
        return Err(
            "Speech was too faint after filtering. Move closer to the mic and try again.".into(),
        );
    }
    let proposed = recommend(candidate, &measured, processed_peak, clipping);
    proposed.apply(&mut candidate);
    let (before, soft_at_risk) = preview(samples, input, stop)?;
    let (after, still_at_risk) = preview(samples, candidate, stop)?;
    Ok(Report {
        name,
        proposed,
        room_db: raw.room.round() as i32,
        speech_db: raw.speech.round() as i32,
        peak_db: db(peak).round() as i32,
        clipping,
        keyboard: raw.keyboard(),
        soft_at_risk,
        still_at_risk,
        previews: [before, after],
    })
}

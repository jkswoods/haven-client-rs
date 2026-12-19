use super::*;
use crate::voice::recording::{Recording, SECONDS};

impl Cut {
    /// Peaks are the square root of the normalised amplitude per millisecond.
    /// Find sustained sound and keep a little breathing room at each edge.
    /// This moves handles only. Quiet passages between words are untouched.
    fn find_sound(&self, start: u32, end: u32) -> Option<(u32, u32)> {
        let peaks = self.peaks.get(start as usize..end as usize)?;
        let threshold = peaks.iter().copied().fold(0., f32::max) * 0.18;
        let voiced = |chunk: &[f32]| chunk.iter().filter(|v| **v > threshold).count() >= 3;
        let first = peaks.windows(6).position(voiced)? as u32;
        let last = peaks.windows(6).rposition(voiced)? as u32 + 6;
        let a = start + first.saturating_sub(55);
        let b = end.min(start + last + 95);
        (b.saturating_sub(a) >= MIN_MS).then_some((a, b))
    }
    pub(super) fn trim_edges(&mut self, maximum: u32) {
        if let Some((a, b)) = self.find_sound(self.start, self.end) {
            self.start = a;
            self.end = b.min(a + maximum);
        }
    }
    pub(super) fn microphone(pcm: Vec<f32>, limit: u32) -> Result<Self, String> {
        let mut cut = Self::new("Microphone".into(), String::new(), pcm, limit)?;
        cut.end = cut.duration;
        let max = upload::max_ms(limit, 3);
        cut.trim_edges(max);
        cut.end = cut.end.min(cut.start + max);
        cut.divisor = upload::best_rate(cut.length(), limit);
        Ok(cut)
    }
}

impl Editor {
    pub(super) fn poll_take(&mut self, ctx: &eg::Context) {
        let Some(recording) = &self.recording else {
            return;
        };
        let Some(result) = recording.poll() else {
            ctx.request_repaint_after(Duration::from_millis(40));
            return;
        };
        self.recording = None;
        match result.and_then(|samples| Cut::microphone(samples, self.kb())) {
            Ok(cut) => {
                self.cut = Some(cut);
                self.note.clear();
            }
            Err(message) => self.note = message,
        }
        ctx.request_repaint();
    }
    pub(super) fn recording_panel(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        height: f32,
        in_call: bool,
    ) -> bool {
        let Some(recording) = &self.recording else {
            return false;
        };
        let elapsed = recording.seconds();
        let mut cancel = false;
        let ready = elapsed > 0.;
        let peaks = recording.peaks();
        let silent = elapsed >= 2. && peaks.iter().all(|&v| v < 9);
        let small = height < 355.;
        ui.set_min_height(height + 84.);
        ui.vertical_centered(|ui| {
            let wave_height = if small { 68. } else { 104. };
            ui.add_space(((height + 84. - 184. - wave_height) * 0.5).max(7.));
            ui.label(w::glyph(i::MIC, 26., p.danger));
            ui.label(bold(
                if ready {
                    "Recording privately"
                } else {
                    "Opening microphone…"
                },
                18.,
            ));
            ui.label(R::new(format!("{elapsed:.1} s  /  {SECONDS} s")).color(p.secondary));
            let (area, _) = ui.allocate_exact_size(
                eg::vec2(ui.available_width().min(540.), wave_height),
                eg::Sense::hover(),
            );
            let painter = ui.painter();
            painter.rect_filled(area, 10, p.rail);
            let wave = area.shrink(12.);
            let count = (wave.width() / 4.).floor() as usize;
            let w = wave.width() / count.max(1) as f32;
            let visible = peaks.len().min(count * 2);
            let offset = peaks.len() - visible;
            for n in 0..count {
                let x = wave.left() + (n as f32 + 0.5) * w;
                let start = (offset + n * 2).min(peaks.len());
                let end = (start + 2).min(peaks.len());
                let strength = peaks[start..end].iter().copied().max().unwrap_or(0) as f32 / 255.;
                let half = (wave.height() * 0.5 * strength).max(1.);
                let color = if start < end {
                    p.accent
                } else {
                    p.muted.gamma_multiply(0.5)
                };
                painter.vline(
                    x,
                    wave.center().y - half..=wave.center().y + half,
                    eg::Stroke::new(2_f32, color),
                );
            }
            let marker = wave.left() + visible as f32 * w * 0.5;
            painter.vline(marker, wave.y_range(), eg::Stroke::new(2_f32, p.danger));
            if silent {
                painter.text(
                    wave.center(),
                    eg::Align2::CENTER_CENTER,
                    "No input detected yet",
                    eg::FontId::proportional(13.),
                    p.secondary,
                );
            }
            ui.label(
                R::new(if in_call {
                    "Your call stays muted until you unmute."
                } else {
                    "Only you can hear the preview."
                })
                .size(13.)
                .color(p.secondary),
            );
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - 250.) * 0.5).max(0.));
                cancel = w::labeled(ui, p, i::X, "Cancel", false, 100., 36.).clicked();
                if ui
                    .add_enabled_ui(elapsed >= 0.10, |ui| {
                        w::labeled(ui, p, i::SQUARE_STOP, "Stop & trim", true, 140., 36.)
                    })
                    .inner
                    .clicked()
                {
                    recording.stop();
                }
            });
        });
        if cancel {
            self.recording = None;
        }
        true
    }
}

impl Board {
    pub fn recording(&self) -> bool {
        self.editor.recording.is_some() || self.triggers.recording()
    }
    pub fn cancel_recording(&mut self) {
        self.triggers.cancel();
        self.cancel_editor_recording();
    }
    pub(in crate::sounds) fn cancel_editor_recording(&mut self) {
        self.editor.recording = None;
    }
    pub(super) fn record(&mut self, scope: &Scope<'_>) {
        if !scope.manage
            || self.editor.editing()
            || self.editor.cut.is_some()
            || self.busy()
            || self.recording()
            || self.editor.choosing.is_some()
        {
            return;
        }
        let Some(devices) = scope.mic else { return };
        self.stop(scope.call);
        self.editor.note.clear();
        self.editor.recording = Some(Recording::start(devices.clone(), scope.call));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trim_keeps_inner_pauses_and_reversible_handles() {
        let mut pcm = vec![0.; 48 * 3200];
        pcm[48 * 730..48 * 1210].fill(0.4);
        pcm[48 * 2300..48 * 2710].fill(-0.6);
        let mut cut = Cut::microphone(pcm.clone(), 1024).unwrap();
        assert!((640..730).contains(&cut.start) && (2710..2840).contains(&cut.end));
        let selected = (cut.start, cut.end);
        cut.trim_edges(30000);
        assert_eq!(selected, (cut.start, cut.end));
        assert!(cut.samples().contains(&0.));
        cut.start = 0;
        cut.end = cut.duration;
        assert_eq!(cut.samples(), pcm);
    }
    #[test]
    fn a_late_first_word_does_not_produce_a_silent_selection() {
        let mut pcm = vec![0.; 48 * 27000];
        pcm[48 * 18000..].fill(0.25);
        let cut = Cut::microphone(pcm, 256).unwrap();
        assert!(cut.start >= 17900 && cut.start < 18000);
        assert!(cut.samples().contains(&0.25));
        let wave = upload::wave(cut.samples(), cut.divisor).unwrap();
        assert!(wave.len() <= 256 * 1024);
    }
    #[test]
    fn a_short_impulse_cannot_collapse_the_selection() {
        let mut pcm = vec![0.; 48 * 600];
        pcm[48 * 440] = 0.45;
        let cut = Cut::microphone(pcm, 1024).unwrap();
        assert_eq!((cut.start, cut.end), (0, 600));
    }
}

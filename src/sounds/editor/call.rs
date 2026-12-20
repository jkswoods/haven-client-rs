//! Transfer an explicit snapshot to the same private editor as an imported file.
//! Arm per call. A change of audience invalidates the prompt as well as the buffer.
use super::*;

#[derive(Default)]
pub(in crate::sounds) struct Clipping {
    prompt: Option<(Instant, Prompt)>,
}
enum Prompt {
    Enable(Vec<i64>),
    Replace(Cut),
}

fn people(call: &Voice) -> Vec<i64> {
    let mut ids = call
        .roster
        .iter()
        .filter_map(|u| u["id"].as_i64())
        .collect::<Vec<_>>();
    ids.sort_unstable();
    ids
}

impl Cut {
    fn from_call(samples: Vec<f32>, limit: u32) -> Result<Self, String> {
        let mut cut = Self::new(
            "Incoming call audio".into(),
            "Call clip".into(),
            samples,
            limit,
        )?;
        // Start near the recent speech, still leaving the whole buffer available.
        let tail = cut
            .peaks
            .iter()
            .rposition(|&peak| peak > 0.12)
            .unwrap_or_default() as u32
            + 1;
        cut.end = (tail + 180).min(cut.duration).max(cut.end);
        cut.start = cut.end.saturating_sub(5000.min(upload::max_ms(limit, 3)));
        cut.divisor = upload::best_rate(cut.length(), limit);
        Ok(cut)
    }
}
impl App {
    pub(crate) fn can_clip(&self) -> bool {
        self.board_ready()
            && self.access_rights.has("manage_soundboard")
            && self.call.as_ref().is_some_and(|v| {
                !v.audio.deaf.load(Relaxed)
                    && !v.audio.stop.load(Relaxed)
                    && !v.audio.output_fault.load(Relaxed)
            })
    }
    pub(in crate::sounds) fn check_clips(&mut self) {
        if !self.can_clip() {
            self.board.clipping.prompt = None;
            if let Some(c) = &self.call {
                if c.audio.clipping() {
                    c.audio.enable_clips(false);
                }
            }
        }
    }
    fn open_cut(&mut self, cut: Cut) {
        let b = &mut self.board;
        b.stop(self.call.as_ref());
        b.open_list();
        b.tab = Tab::Add;
        b.editor.cut = Some(cut);
        b.editor.note.clear();
        self.nav.narrow = false;
    }
    pub(crate) fn call_clip(&mut self) {
        if !self.can_clip() {
            return;
        }
        let Some(c) = self.call.as_ref() else { return };
        if !c.audio.clipping() {
            self.board.clipping.prompt = Some((c.start, Prompt::Enable(people(c))));
            self.nav.narrow = false;
            return;
        }
        let editor = &self.board.editor;
        if editor.recording.is_some() || editor.choosing.is_some() || editor.saving() {
            self.status = "Finish the current sound first.".into();
            return;
        }
        match c
            .audio
            .recent_audio()
            .and_then(|samples| Cut::from_call(samples, editor.kb()))
        {
            Err(e) => self.status = e,
            Ok(cut) if editor.cut.is_some() || editor.parked.is_some() || editor.edit.is_some() => {
                self.board.clipping.prompt = Some((c.start, Prompt::Replace(cut)));
            }
            Ok(cut) => self.open_cut(cut),
        }
    }
    pub(crate) fn clip_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        let Some((start, prompt)) = self.board.clipping.prompt.take() else {
            return;
        };
        let Some(c) = self
            .call
            .as_ref()
            .filter(|v| v.start == start && self.can_clip())
        else {
            return;
        };
        let enable = matches!(prompt, Prompt::Enable(_));
        if matches!(&prompt,Prompt::Enable(ids) if *ids!=people(c)) {
            self.status =
                "Call membership changed. Check with everyone before enabling clips.".into();
            return;
        }
        let mut accept = false;
        let mut cancel = false;
        let modal=eg::Modal::new("call-clips".into()).frame(w::panel(p)).show(ctx,|ui|{
            ui.set_width((ctx.content_rect().width()-80.).clamp(286.,408.));
            ui.horizontal(|ui|{
                ui.label(w::glyph(i::SCISSORS,21.,p.accent));
                ui.label(bold(if enable{"Enable call clips?"}else{"Replace the current edit?"},19.));
            });
            ui.add_space(8.);
            if enable {
                ui.label("Ask everyone first. Haven keeps up to 30 seconds of incoming call audio in memory on this device. Other members won’t see an indicator.");
                ui.add_space(6.);
                ui.label(R::new("Use Clip last 30s to trim and preview. Only your selection is uploaded when you choose Upload sound. Buffering stops when you deafen, leave or someone joins.").color(p.secondary));
            } else {
                ui.label("Your new clip is ready. Opening it will discard the unsaved sound in the editor.");
            }
            ui.add_space(12.);
            ui.horizontal_wrapped(|ui|{
                accept=w::labeled(ui,p,i::SCISSORS,if enable{"Enable for this call"}else{"Replace edit"},true,182.,36.).clicked();
                cancel=w::hand(ui.button("Cancel")).clicked();
            });
        });
        if accept {
            match prompt {
                Prompt::Enable(_) => c.audio.enable_clips(true),
                Prompt::Replace(cut) => self.open_cut(cut),
            }
        } else if !cancel && !modal.should_close() {
            self.board.clipping.prompt = Some((start, prompt));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn favours_recent_speech_and_exports_only_the_cut() {
        let mut audio = vec![0.; 30 * 48000];
        audio[23 * 48000..25 * 48000].fill(0.3);
        audio[5..48000].fill(0.6);
        let c = Cut::from_call(audio, 256).unwrap();
        assert_eq!((c.window, c.start, c.end), ((0, 30000), 20180, 25180));
        assert_eq!(c.samples().len(), 5 * 48000);
        assert!(!c.samples().contains(&0.6));
        assert!(upload::wave(c.samples(), c.divisor).unwrap().len() <= 256 * 1024);
        let c = Cut::from_call(vec![0.25; 48000], 1024).unwrap();
        assert_eq!((c.start, c.end), (0, 1000));
    }
}

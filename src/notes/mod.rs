//! Voice notes are ordinary Haven files. Only an explicit Play starts a
//! download. Protected files use the same decryption path as Save.
mod player;
use crate::{
    chat::preview,
    eg,
    files::{self, Attachment, Pending},
    icons as i,
    messages::Action,
    sounds,
    theme::Palette,
    widgets as w, App, Value,
};
#[cfg(not(test))]
pub(crate) use player::pump;
pub use player::{Button, Key, Player};

pub fn audio(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "mp3" | "wav" | "m4a" | "webm" | "aac" | "flac" | "ogg" | "oga" | "opus"
        )
    })
}
fn stamp(seconds: f32) -> String {
    let n = seconds.floor() as u32;
    format!("{}:{:02}", n / 60, n % 60)
}
enum Choice {
    Press(Button),
    Save,
}

impl Player {
    fn row(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        key: &Key,
        name: &str,
        encrypted: bool,
        max_width: f32,
    ) -> Option<Choice> {
        let current = self.track(key);
        let overview = current.and_then(|c| c.overview.as_ref());
        let (position, playing) = current.map(|c| c.position()).unwrap_or_default();
        let error = current.and_then(|c| c.error.as_deref());
        let loading = current.is_some() && error.is_none() && overview.is_none();
        let (rect, r) = ui.allocate_exact_size(
            eg::vec2(ui.available_width().min(max_width), 66.),
            eg::Sense::hover(),
        );
        if !ui.is_rect_visible(rect) {
            return None;
        }
        if let Some(current) = current {
            current.seen.set(ui.ctx().cumulative_pass_nr());
        }
        let draw = ui.painter_at(rect);
        draw.rect_filled(rect, p.radius, p.card);
        let center = rect.left_center() + eg::vec2(27., 0.);
        let play = ui.interact(
            eg::Rect::from_center_size(center, eg::Vec2::splat(38.)),
            r.id.with("play"),
            eg::Sense::click(),
        );
        let (glyph, label, button) = if error.is_some() {
            (i::REFRESH_CW, "Try again", Button::Toggle)
        } else if loading {
            (i::SQUARE_STOP, "Cancel loading", Button::Stop)
        } else if playing {
            (i::PAUSE, "Pause", Button::Toggle)
        } else {
            (i::PLAY, "Play privately", Button::Toggle)
        };
        draw.circle_filled(
            center,
            18.,
            if play.hovered() {
                p.accent.gamma_multiply(0.82)
            } else {
                p.accent
            },
        );
        w::icon(&draw, center, glyph, 18., p.on_accent);
        play.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, true, label));
        let mut action = w::hand(play)
            .on_hover_text(label)
            .clicked()
            .then_some(Choice::Press(button));
        let draft = key == &Key::Draft;
        let save_rect = eg::Rect::from_center_size(
            rect.right_center() - eg::vec2(20., 0.),
            eg::Vec2::splat(32.),
        );
        let save = ui.interact(save_rect, r.id.with("save"), eg::Sense::click());
        if save.hovered() {
            draw.rect_filled(save_rect, 7, p.hover);
        }
        w::icon(
            &draw,
            save_rect.center(),
            if draft { i::X } else { i::DOWNLOAD },
            18.,
            p.secondary,
        );
        let save_title = if draft {
            "Remove voice note"
        } else {
            "Save audio…"
        };
        save.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, true, save_title));
        if w::hand(save).on_hover_text(save_title).clicked() {
            action = Some(Choice::Save)
        }
        let left = rect.left() + 55.;
        let right = (save_rect.left() - 5.).max(left + 10.);
        let title_y = rect.top() + 18.;
        let mut title_x = left;
        if encrypted {
            w::icon(
                &draw,
                eg::pos2(left + 6., title_y),
                i::LOCK_KEYHOLE,
                13.,
                p.muted,
            );
            title_x += 18.;
        }
        let clock = overview
            .map(|info| format!("{} / {}", stamp(position), stamp(info.duration)))
            .unwrap_or_default();
        let time_w = if clock.is_empty() { 0. } else { 86. };
        if !clock.is_empty() {
            draw.text(
                eg::pos2(right, title_y),
                eg::Align2::RIGHT_CENTER,
                clock,
                eg::FontId::proportional(12.),
                p.secondary,
            );
        }
        if right - time_w > title_x + 12. {
            let line = eg::Rect::from_min_max(
                eg::pos2(title_x, rect.top()),
                eg::pos2(right - time_w, title_y + 12.),
            );
            draw.with_clip_rect(line).text(
                line.left_center() + eg::vec2(0., 3.),
                eg::Align2::LEFT_CENTER,
                preview(
                    if name == "Voice note.wav" {
                        "Voice note"
                    } else {
                        name
                    },
                    (line.width() / 7.7) as usize,
                ),
                eg::FontId::proportional(14.),
                p.text,
            );
        }
        let wave = eg::Rect::from_min_max(
            eg::pos2(left, rect.top() + 32.),
            eg::pos2(right, rect.bottom() - 8.),
        );
        if let Some(info) = overview {
            let bars = (wave.width() / 3.5).max(1.) as usize;
            let progress = (position / info.duration.max(0.001)).clamp(0., 1.);
            for n in 0..bars {
                let fraction = (n as f32 + 0.5) / bars as f32;
                let start = n * info.peaks.len() / bars;
                let end = ((n + 1) * info.peaks.len() / bars)
                    .max(start + 1)
                    .min(info.peaks.len());
                let peak = info.peaks[start..end].iter().copied().fold(0., f32::max);
                let h = (peak * 11.).max(1.);
                let x = eg::lerp(wave.x_range(), fraction);
                draw.vline(
                    x,
                    wave.center().y - h..=wave.center().y + h,
                    eg::Stroke::new(
                        2_f32,
                        if fraction <= progress {
                            p.accent
                        } else {
                            p.muted
                        },
                    ),
                );
            }
            let seek = w::hand(ui.interact(wave, r.id.with("seek"), eg::Sense::click_and_drag()));
            if let Some(pos) = seek
                .interact_pointer_pos()
                .filter(|_| seek.dragged() || seek.clicked())
            {
                action = Some(Choice::Press(Button::Seek(eg::remap_clamp(
                    pos.x,
                    wave.x_range(),
                    0.0..=1.0,
                ))));
            } else if let Some(pos) = seek.hover_pos() {
                let fraction = eg::remap_clamp(pos.x, wave.x_range(), 0.0..=1.0);
                seek.on_hover_text(stamp(info.duration * fraction));
            }
        } else {
            let text = error.unwrap_or(if loading {
                "Loading audio…"
            } else if draft {
                "Ready to send"
            } else {
                "Play audio"
            });
            draw.with_clip_rect(wave).text(
                wave.left_center(),
                eg::Align2::LEFT_CENTER,
                preview(text, (wave.width() / 7.).max(1.) as usize),
                eg::FontId::proportional(13.),
                if error.is_some() { p.danger } else { p.muted },
            );
            if let Some(reason) = error {
                r.on_hover_text(reason);
            }
        }
        action
    }
}

impl App {
    pub fn audio_row(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        message: i64,
        file: &Attachment,
        max_width: f32,
    ) -> Option<Action> {
        let key = Key::Message(message, file.path.clone());
        match self
            .player
            .row(ui, p, &key, &file.name, file.encrypted, max_width)?
        {
            Choice::Press(button) => Some(Action::Audio(file.clone(), button)),
            Choice::Save => Some(Action::File(file.clone())),
        }
    }

    pub fn play_audio(&mut self, ctx: &eg::Context, msg: &Value, file: Attachment, button: Button) {
        let Some(id) = msg["id"].as_i64() else { return };
        let key = Key::Message(id, file.path.clone());
        if self.player.act(&key, button) || !matches!(button, Button::Toggle) {
            return;
        }
        if self.retry.is_some() {
            self.status = "Reconnect to load this recording.".into();
            return;
        }
        if self
            .call
            .as_ref()
            .is_some_and(|c| c.audio.deaf.load(std::sync::atomic::Ordering::Relaxed))
        {
            self.status = "Undeafen to play audio.".into();
            return;
        }
        let cipher = if file.encrypted {
            let Some(cipher) = self.dm.file_key(&self.active, file.epoch) else {
                self.status = "Unlock this attachment first.".into();
                return;
            };
            Some(cipher.clone())
        } else {
            None
        };
        let (host, token) = (self.host.clone(), self.token.clone());
        self.player.play(
            ctx,
            key,
            file.name.clone(),
            self.devices.devices.output.clone(),
            move || {
                let bytes = files::download(&host, &token, &file.path)?;
                let data = if let Some(cipher) = cipher {
                    cipher.open(&bytes)?
                } else {
                    bytes
                };
                sounds::decode_attachment(data, &file.name)
            },
        );
    }

    pub fn pending_note(&mut self, ui: &mut eg::Ui, p: Palette) {
        let Some(Pending::Note(data)) = &self.files.pending else {
            return;
        };
        match self
            .player
            .row(ui, p, &Key::Draft, "Voice note.wav", false, 418.)
        {
            Some(Choice::Save) => {
                self.player.stop_key(&Key::Draft);
                self.files.pending = None;
            }
            Some(Choice::Press(button))
                if !self.player.act(&Key::Draft, button) && matches!(button, Button::Toggle) =>
            {
                let data = data.clone();
                self.player.play(
                    ui.ctx(),
                    Key::Draft,
                    "Voice note".into(),
                    self.devices.devices.output.clone(),
                    move || sounds::decode_attachment(data.to_vec(), "note.wav"),
                );
            }
            _ => {}
        }
    }

    pub fn audio_changes(&mut self, event: &str, data: &Value) {
        if matches!(
            event,
            "message-deleted" | "message-burned" | "message-edited" | "message-nsfw"
        ) && data["channelCode"] == self.active["code"]
            && self
                .player
                .active
                .as_ref()
                .is_some_and(|a| matches!(a.key,Key::Message(id,_) if data["messageId"]==id))
        {
            self.player.stop();
        }
    }

    pub fn poll_audio(&mut self, ctx: &eg::Context) {
        let Some(active) = &self.player.active else {
            return;
        };
        if self
            .call
            .as_ref()
            .is_some_and(|c| c.audio.deaf.load(std::sync::atomic::Ordering::Relaxed))
            || self.board.open
            || self.devices.open
            || matches!(active.key, Key::Draft)
                && !matches!(self.files.pending, Some(Pending::Note(_)))
        {
            self.player.stop();
        } else {
            self.player.tick(ctx);
        }
    }
    pub fn audio_controls(&mut self, ui: &mut eg::Ui, p: Palette) {
        let Some(active) = &self.player.active else {
            return;
        };
        if !matches!(active.key, Key::Message(..))
            || !active.position().1
            || ui
                .ctx()
                .cumulative_pass_nr()
                .saturating_sub(active.seen.get())
                <= 1
        {
            return;
        }
        let caption = preview(&active.name, 34);
        ui.horizontal(|ui| {
            if w::tool(ui, p, i::SQUARE_STOP, "Stop audio", false).clicked() {
                self.player.stop();
            }
            ui.colored_label(p.secondary, format!("Playing · {caption}"));
        });
    }
}

#[cfg(test)]
mod tests;

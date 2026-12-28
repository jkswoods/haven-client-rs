//! The guide is part of the signed build and is available offline. Only the
//! real desktop entry point records a launch, never the updater's health check,
//! a plugin worker or the example renderer.
use super::*;
use crate::call_ui::CallAction as Action;
use crate::widgets::dialog::region;
use semver::Version;
use std::path::Path;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const MARKER: &str = "whats-new.version";
#[cfg(test)]
mod tests;

struct Story {
    name: &'static str,
    hint: &'static str,
    tab: &'static str,
    icon: char,
    heading: &'static str,
    summary: &'static str,
    how: &'static str,
    screenshot: &'static [u8],
    // Focus on the relevant controls at thumbnail size. The full screenshot
    // opens inside the same modal, without leaving Haven.
    focus: [f32; 4],
    compact_focus: [f32; 4],
    action: Option<(Action, &'static str)>,
}
const STORIES: &[Story] = &[
    Story {
        name: "Screen sharing",
        tab: "Share",
        hint: "A private preview",
        icon: i::MONITOR,
        heading: "See what you’re about to share",
        summary: "Check the picture and call name. Pick Smooth for games, Detail for text or Save data for slower connections.",
        how: "In a call, open the three-dot menu and choose Share screen. Pick a window or display, then Start sharing.",
        screenshot: include_bytes!("../../docs/share-settings.png"),
        focus: [0.205, 0.229, 0.795, 0.674],
        compact_focus: [0.205, 0.434, 0.795, 0.674],
        action: Some((Action::Share, "Choose window…")),
    },
    Story {
        name: "Game audio",
        tab: "Sound",
        hint: "Check before going live",
        icon: i::AUDIO_WAVEFORM,
        heading: "Check that Haven hears the game",
        summary: "A game can play sound from a different app. Test its audio privately for eight seconds before you go live.",
        how: "Play game sound. Choose Add app audio, pick the app, then Use app and Check sound. On Windows, look for Active audio session.",
        screenshot: include_bytes!("../../docs/share-audio.png"),
        focus: [0.043, 0.072, 0.957, 0.61],
        compact_focus: [0.043, 0.24, 0.957, 0.475],
        action: None,
    },
    Story {
        name: "Live controls",
        tab: "Live",
        hint: "Pause or switch",
        icon: i::REFRESH_CW,
        heading: "Switch windows without losing viewers",
        summary: "Pause hides your picture and silences the shared app. Your mic and camera keep their settings. Viewers stay connected.",
        how: "Choose Switch window in the live bar. Check the preview, then Switch and resume. Use App audio to change the sound source separately.",
        screenshot: include_bytes!("../../docs/share-live.png"),
        focus: [0.253, 0.092, 0.996, 0.49],
        compact_focus: [0.542, 0.098, 0.988, 0.246],
        action: Some((Action::Health, "Call health")),
    },
    Story {
        name: "Picture-in-picture",
        tab: "Watch",
        hint: "Keep chat in reach",
        icon: i::PANEL_RIGHT,
        heading: "Keep watching while you chat",
        summary: "Choose Watch or a caller’s LIVE badge to open a floating player. Drag it above chat, resize it or fold it away to keep listening.",
        how: "Double-click the picture to expand it. Press Esc to float it again. Choose Dock above chat to keep the player in place.",
        screenshot: include_bytes!("../../docs/picture-in-picture.png"),
        focus: [0.592, 0.091, 0.997, 0.403],
        compact_focus: [0.65, 0.202, 0.994, 0.382],
        action: None,
    },
    Story {
        name: "Zoom and focus",
        tab: "Zoom",
        hint: "Up to four feeds",
        icon: i::ZOOM_IN,
        heading: "Take a closer look",
        summary: "Open the player title to choose more feeds. Select a tile for its sound. Zoom changes only your view.",
        how: "In the large player or separate window, scroll over the picture to zoom up to 4×. Drag to pan. Double-click to fit the whole picture again.",
        screenshot: include_bytes!("../../docs/video-viewer.png"),
        focus: [0.013, 0.015, 0.988, 0.978],
        compact_focus: [0.598, 0.015, 0.987, 0.153],
        action: None,
    },
];

/// Compare the highest launched version, including numeric prerelease fields.
/// The first version with a marker recognises old installs by their local
/// settings alone. It never needs to read a login, server address or account.
fn upgraded(root: &Path, current: &Version) -> std::io::Result<bool> {
    let marker = root.join(MARKER);
    let last = match fs::read_to_string(&marker) {
        Ok(text) => Version::parse(text.trim()).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if last
        .as_ref()
        .is_some_and(|v| !current.cmp_precedence(v).is_gt())
    {
        return Ok(false);
    }
    let prior = last.is_some()
        || [
            "server",
            "servers.json",
            "voice.json",
            "updates.json",
            "chat.json",
        ]
        .iter()
        .any(|file| root.join(file).is_file());
    fs::create_dir_all(root)?;
    let pending = root.join(format!("{MARKER}.{}.tmp", std::process::id()));
    fs::write(&pending, current.to_string())?;
    fs::rename(pending, marker)?;
    Ok(prior)
}

#[derive(Default)]
pub(crate) struct Guide {
    visible: bool,
    index: usize,
    enlarged: bool,
    texture: Option<eg::TextureHandle>,
}

impl Guide {
    #[cfg(feature = "preview-examples")]
    pub(crate) fn example(index: usize, enlarged: bool) -> Self {
        Self {
            visible: true,
            index: index.min(STORIES.len() - 1),
            enlarged,
            texture: None,
        }
    }
    pub(super) fn on_launch(root: &Path) -> Self {
        let visible =
            upgraded(root, &Version::parse(VERSION).expect("Cargo version")).unwrap_or(false);
        Self {
            visible,
            ..Self::default()
        }
    }
    pub(super) fn open(&mut self) {
        *self = Self {
            visible: true,
            ..Self::default()
        };
    }
    pub(super) fn is_open(&self) -> bool {
        self.visible
    }
    fn select(&mut self, index: usize) {
        if self.index != index && index < STORIES.len() {
            self.index = index;
            self.texture = None;
            self.enlarged = false;
        }
    }
    fn screenshot(&mut self, ui: &mut eg::Ui, p: Palette, space: eg::Vec2) -> bool {
        let story = &STORIES[self.index];
        let texture = self.texture.get_or_insert_with(|| {
            let image = crate::media::decode(story.screenshot, 1400)
                .expect("embedded release screenshot")
                .remove(0)
                .0;
            ui.ctx()
                .load_texture(format!("release-{}", story.name), image, Default::default())
        });
        let focus = if self.enlarged {
            [0., 0., 1., 1.]
        } else if space.y < 150. {
            story.compact_focus
        } else {
            story.focus
        };
        let uv = eg::Rect::from_min_max(eg::pos2(focus[0], focus[1]), eg::pos2(focus[2], focus[3]));
        let native = texture.size_vec2() * uv.size();
        let fit = (space.x / native.x).min(space.y / native.y);
        let (rect, response) = ui.allocate_exact_size(space, eg::Sense::click());
        ui.painter().rect_filled(rect, 9, p.nav);
        let image = eg::Rect::from_center_size(rect.center(), native * fit);
        eg::Image::new(&*texture)
            .uv(uv)
            .corner_radius(7)
            .paint_at(ui, image);
        let label = if self.enlarged {
            "Back to the guide"
        } else {
            "Enlarge screenshot"
        };
        response.widget_info(|| {
            eg::WidgetInfo::labeled(eg::WidgetType::Button, response.enabled(), label)
        });
        let button =
            eg::Rect::from_min_size(rect.right_bottom() - eg::vec2(32., 32.), eg::vec2(26., 26.));
        ui.painter().rect_filled(button, 6, p.rail);
        w::icon(
            ui.painter(),
            button.center(),
            if self.enlarged {
                i::ZOOM_OUT
            } else {
                i::MAXIMIZE_2
            },
            15.,
            p.text,
        );
        w::hand(response).on_hover_text(label).clicked()
    }
    fn contents(&mut self, ui: &mut eg::Ui, p: Palette, body: eg::Rect) {
        let wide = body.width() >= 650. && body.height() >= 333.;
        let mut content = body;
        if wide {
            let mut nav = body;
            nav.max.x = nav.min.x + 202.;
            let mut menu = region(ui, nav, "release-sections");
            let gap = menu.spacing().item_spacing.y;
            let row = ((nav.height() + gap) / STORIES.len() as f32 - gap).min(65.);
            for (n, story) in STORIES.iter().enumerate() {
                let selected = n == self.index;
                let (area, r) =
                    menu.allocate_exact_size(eg::vec2(nav.width(), row), eg::Sense::click());
                r.widget_info(|| {
                    eg::WidgetInfo::selected(
                        eg::WidgetType::SelectableLabel,
                        r.enabled(),
                        selected,
                        story.name,
                    )
                });
                let paint = menu.painter();
                if selected || r.hovered() || r.has_focus() {
                    paint.rect_filled(area, 9, if selected { p.active } else { p.hover });
                }
                let tint = if selected { p.accent } else { p.secondary };
                w::icon(paint, area.min + eg::vec2(21., 22.), story.icon, 17., tint);
                let mut title = region(
                    &mut menu,
                    eg::Rect::from_min_max(area.min + eg::vec2(40., 12.), area.max),
                    story.name,
                );
                title.spacing_mut().item_spacing.y = 4.;
                for text in [
                    bold(story.name, 14.).color(if selected { p.accent } else { p.text }),
                    R::new(story.hint).size(12.).color(p.secondary),
                ] {
                    title.add(
                        eg::Label::new(text)
                            .truncate()
                            .selectable(false)
                            .sense(eg::Sense::hover()),
                    );
                }
                if w::hand(r).clicked() {
                    self.select(n);
                }
            }
            content.min.x = nav.max.x + 22.;
        } else {
            let mut nav = body;
            nav.max.y = nav.min.y + 36.;
            let mut menu = region(ui, nav, "release-tabs");
            menu.horizontal(|ui| {
                let gap = ui.spacing().item_spacing.x;
                let width = (nav.width() + gap) / STORIES.len() as f32 - gap;
                for (n, story) in STORIES.iter().enumerate() {
                    let r = ui.add_sized(
                        [width, 32.],
                        eg::Button::selectable(n == self.index, R::new(story.tab).size(13.)),
                    );
                    if w::hand(r).clicked() {
                        self.select(n);
                    }
                }
            });
            content.min.y += 46.;
        }
        let story = &STORIES[self.index];
        let mut panel = region(ui, content, "release-detail");
        eg::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("story", self.index))
            .show(&mut panel, |ui| {
                ui.set_width((content.width() - 10.).max(200.));
                ui.spacing_mut().item_spacing.y = 9.;
                ui.label(bold(story.heading, 21.).color(p.text));
                ui.label(R::new(story.summary).size(14.).color(p.secondary));
                let space = eg::vec2(
                    ui.available_width(),
                    (content.bottom() - ui.next_widget_position().y - 102.).clamp(92., 252.),
                );
                if self.screenshot(ui, p, space) {
                    self.enlarged = true;
                }
                ui.label(bold("How to try it", 14.).color(p.text));
                ui.label(R::new(story.how).size(14.).color(p.secondary));
            });
    }

    pub(crate) fn show(
        &mut self,
        ctx: &eg::Context,
        p: Palette,
        can_open: impl Fn(Action) -> bool,
    ) -> Option<Action> {
        if !self.visible {
            return None;
        }
        let mut close = false;
        let mut action = None;
        let was_large = self.enlarged;
        let limit = if was_large {
            eg::vec2(1152., 850.)
        } else {
            eg::vec2(790., 560.)
        };
        let size = (ctx.content_rect().size() - eg::vec2(32., 36.)).min(limit);
        let modal = eg::Modal::new("release-highlights".into())
            .frame(w::panel(p).inner_margin(0))
            .show(ctx, |ui| {
                let (full, _) = ui.allocate_exact_size(size, eg::Sense::hover());
                let mut inner = full.shrink2(eg::vec2(18., 14.));
                let mut header = inner;
                header.max.y = inner.top() + 34.;
                let mut title = region(ui, header, "release-header");
                title.horizontal(|ui| {
                    ui.label(w::glyph(i::SPARKLES, 21., p.accent));
                    ui.label(bold(
                        if was_large {
                            STORIES[self.index].name
                        } else {
                            "What’s new"
                        },
                        20.,
                    ));
                    ui.label(R::new(VERSION).color(p.secondary).size(13.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(
                            ui,
                            p,
                            i::X,
                            if was_large {
                                "Back to guide"
                            } else {
                                "Close guide"
                            },
                            false,
                        )
                        .clicked();
                    });
                });
                inner.min.y = header.max.y + 14.;
                if was_large {
                    let mut canvas = region(ui, inner, "release-enlarged");
                    close |= self.screenshot(&mut canvas, p, inner.size());
                    return;
                }
                let mut footer = inner;
                footer.min.y = footer.bottom() - 38.;
                inner.max.y = footer.top() - 19.;
                ui.painter()
                    .hline(footer.x_range(), footer.top() - 10., w::stroke(p));
                if ctx.input(|s| s.key_pressed(eg::Key::ArrowRight)) {
                    self.select(self.index + 1);
                }
                if ctx.input(|s| s.key_pressed(eg::Key::ArrowLeft)) {
                    self.select(self.index.saturating_sub(1));
                }
                self.contents(ui, p, inner);
                let mut controls = region(ui, footer, "release-actions");
                controls.horizontal(|ui| {
                    let story = &STORIES[self.index];
                    if let Some((dest, label)) = story.action.filter(|(dest, _)| can_open(*dest)) {
                        if w::labeled(ui, p, story.icon, label, false, 177., 36.).clicked() {
                            action = Some(dest);
                            close = true;
                        }
                    }
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        let last = self.index + 1 == STORIES.len();
                        let (icon, label) = if last {
                            (i::CHECK, "Done")
                        } else {
                            (i::ARROW_RIGHT, "Next")
                        };
                        if w::labeled(ui, p, icon, label, true, 99., 36.).clicked() {
                            if last {
                                close = true;
                            } else {
                                self.select(self.index + 1);
                            }
                        }
                        if self.index > 0
                            && w::tool(ui, p, i::CHEVRON_LEFT, "Previous highlight", false)
                                .clicked()
                        {
                            self.select(self.index - 1);
                        }
                        ui.label(
                            R::new(format!("{} of {}", self.index + 1, STORIES.len()))
                                .color(p.secondary)
                                .size(13.),
                        );
                    });
                });
            });
        if modal.should_close() || close {
            if was_large {
                self.enlarged = false;
            } else {
                *self = Self::default();
            }
            ctx.request_repaint();
        }
        action
    }
}

//! The guide is part of the signed build and is available offline. Only the
//! real desktop entry point records a launch, never the updater's health check,
//! a plugin worker or the example renderer.
use super::*;
use crate::widgets::dialog::region;
use semver::Version;
use std::path::Path;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const MARKER: &str = "whats-new.version";
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Themes,
    Sounds,
    Links,
    Profile,
    Overlays,
}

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
    compact_y: [f32; 2],
    action: Option<(Action, &'static str)>,
}
const STORIES: &[Story] = &[
    Story {
        name: "Themes & settings",
        tab: "Themes",
        hint: "18 palettes",
        icon: i::PALETTE,
        heading: "Preview a theme before switching",
        summary: "Compare 18 light and dark themes, including Darcula, Dracula, Nord and both Solarized palettes.",
        how: "Search Settings for a theme by name. Choose its preview to apply it.",
        screenshot: include_bytes!("../../docs/themes-darcula.png"),
        focus: [0.079, 0.206, 0.921, 0.653],
        compact_y: [0.21, 0.425],
        action: Some((Action::Themes, "Browse themes")),
    },
    Story {
        name: "Soundboard",
        tab: "Sounds",
        hint: "Play from the list",
        icon: i::AUDIO_LINES,
        heading: "Pick a sound and play it",
        summary: "The soundboard opens on Sounds. Your wheel, game controls and voice triggers each have their own tab.",
        how: "Choose Play to share a clip in voice. Outside a call, only you hear it. Use Edit to trim it.",
        screenshot: include_bytes!("../../docs/soundboard.png"),
        focus: [0.046, 0.054, 0.954, 0.635],
        compact_y: [0.246, 0.495],
        action: Some((Action::Sounds, "Open soundboard")),
    },
    Story {
        name: "Link previews",
        tab: "Links",
        hint: "Steam and GitHub",
        icon: i::LINK_2,
        heading: "Browse games right in chat",
        summary: "Steam tags show games, prices and reviews. GitHub cards show issue and pull request status. You control when previews refresh.",
        how: "Choose Load games on a Steam tag. Use Refresh preview to check prices again.",
        screenshot: include_bytes!("../../docs/link-previews/steam-tags.png"),
        focus: [0.115, 0.23, 0.95, 0.94],
        compact_y: [0.32, 0.605],
        action: Some((Action::Links, "Link settings")),
    },
    Story {
        name: "Picture shape",
        tab: "Profile",
        hint: "Photos and initials",
        icon: i::USER_ROUND,
        heading: "See your shape across Haven",
        summary: "The shape you pick for your profile now follows your photo or initials into chat, member lists and calls.",
        how: "Choose a shape under Picture shape, check the preview and select Save changes.",
        screenshot: include_bytes!("../../docs/profile-shapes.png"),
        focus: [0.14, 0.135, 0.86, 0.574],
        compact_y: [0.456, 0.574],
        action: Some((Action::Profile, "Edit profile")),
    },
    Story {
        name: "Call overlays",
        tab: "Overlays",
        hint: "Transparent edges",
        icon: i::GAMEPAD_2,
        heading: "Keep your game in view",
        summary: "The caller list and floating controls now have transparent edges, removing the black boxes around them.",
        how: "Open Call overlays to choose a corner, adjust opacity or show only the people speaking.",
        screenshot: include_bytes!("../../docs/call-overlays.png"),
        focus: [0.28, 0.191, 0.941, 0.593],
        compact_y: [0.286, 0.584],
        action: Some((Action::Overlays, "Overlay settings")),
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
            [
                story.focus[0],
                story.compact_y[0],
                story.focus[2],
                story.compact_y[1],
            ]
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

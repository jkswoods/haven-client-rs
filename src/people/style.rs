//! Small, typed drafts. A field without a draft continues to follow Haven,
//! including a late reply to get-user-profile while Settings is opening.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(super) enum Page {
    #[default]
    About,
    Pictures,
    Colours,
    Links,
    Activity,
}
#[derive(Default)]
pub(super) struct Style {
    pub page: Page,
    banner: Option<Option<C>>,
    gradient: Option<Option<[C; 2]>>,
    links: Option<Vec<Link>>,
}
#[derive(Default, Clone)]
struct Link {
    label: String,
    url: String,
}
impl Link {
    fn clean(&self) -> Option<Value> {
        let label = self.label.trim();
        let raw = self.url.trim();
        if label.is_empty()
            || label.encode_utf16().count() > 32
            || label.chars().any(|c| {
                c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
            || raw.encode_utf16().count() > 300
            || raw.chars().any(char::is_whitespace)
            || !raw.get(..8)?.eq_ignore_ascii_case("https://")
        {
            return None;
        }
        let url = crate::media::external(raw)?;
        if url.scheme() != "https" || url.as_str().len() > 300 {
            return None;
        }
        Some(json!({"label":label,"url":url.as_str()}))
    }
}
fn links(person: &Value) -> impl Iterator<Item = Link> + '_ {
    person["profileLinks"]
        .as_array()
        .into_iter()
        .flatten()
        .take(5)
        .map(|l| Link {
            label: s(l, "label").chars().take(33).collect(),
            url: s(l, "url").chars().take(301).collect(),
        })
}
fn hex(c: C) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}
fn field(ui: &mut eg::Ui, label: &str, c: &mut C) -> bool {
    ui.horizontal(|ui| {
        let mut rgb = [c.r(), c.g(), c.b()];
        let changed = w::hand(ui.color_edit_button_srgb(&mut rgb)).changed();
        if changed {
            *c = C::from_rgb(rgb[0], rgb[1], rgb[2]);
        }
        ui.label(label);
        ui.monospace(hex(*c));
        changed
    })
    .inner
}
pub(super) fn banner(person: &Value) -> Option<C> {
    theme::color(s(person, "bannerColor"))
}
pub(super) fn gradient(person: &Value) -> Option<[C; 2]> {
    let t = &person["profileTheme"];
    Some([theme::color(s(t, "top"))?, theme::color(s(t, "bottom"))?])
}
impl Style {
    pub fn tabs(&mut self, ui: &mut eg::Ui, p: Palette) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (label, page) in [
                ("About", Page::About),
                ("Pictures", Page::Pictures),
                ("Colours", Page::Colours),
                ("Links", Page::Links),
                ("Activity", Page::Activity),
            ] {
                w::dialog::tab(ui, p, &mut self.page, page, label);
            }
        });
    }
    pub fn banner(&self, u: &Value) -> Option<C> {
        self.banner.unwrap_or_else(|| banner(u))
    }
    pub fn gradient(&self, u: &Value) -> Option<[C; 2]> {
        self.gradient.unwrap_or_else(|| gradient(u))
    }
    pub fn colours(&mut self, ui: &mut eg::Ui, p: Palette, u: &Value) {
        w::caption(ui, p, "Banner");
        let mut c = self.banner(u).unwrap_or(p.accent);
        if field(ui, "Banner colour", &mut c) {
            self.banner = Some(Some(c));
        }
        if w::hand(ui.small_button("Use automatic colour")).clicked() {
            self.banner = Some(None);
        }
        if u["banner"].is_string() {
            ui.weak("Your banner picture covers this colour.");
        }
        ui.add_space(6.);
        w::caption(ui, p, "Card tint");
        let mut colors = self.gradient(u).unwrap_or([p.accent, p.link]);
        let top = field(ui, "Top", &mut colors[0]);
        let bottom = field(ui, "Bottom", &mut colors[1]);
        if top || bottom {
            self.gradient = Some(Some(colors));
        }
        if self.gradient(u).is_none() {
            if w::hand(ui.button("Use these colours")).clicked() {
                self.gradient = Some(Some(colors));
            }
        } else if w::hand(ui.small_button("Remove card tint")).clicked() {
            self.gradient = Some(None);
        }
        ui.weak("Haven Native softens the tint to keep text readable.");
    }
    pub fn edit_links(&mut self, ui: &mut eg::Ui, p: Palette, u: &Value, loaded: bool) {
        if !loaded && self.links.is_none() {
            ui.label("Waiting for your saved links…");
            return;
        }
        let draft = self.links.get_or_insert_with(|| links(u).collect());
        ui.weak("Add up to five public HTTPS links. People can see the website address.");
        let mut remove = None;
        for (n, link) in draft.iter_mut().enumerate() {
            ui.push_id(n, |ui| {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 93.).max(50.);
                    ui.edit(
                        eg::TextEdit::singleline(&mut link.label)
                            .char_limit(32)
                            .desired_width(width)
                            .hint_text("Label")
                            .margin(5),
                    );
                    if w::hand(ui.button("Remove")).clicked() {
                        remove = Some(n);
                    }
                });
                ui.edit(
                    eg::TextEdit::singleline(&mut link.url)
                        .char_limit(300)
                        .desired_width(ui.available_width() - 12.)
                        .margin(5)
                        .hint_text("https://example.com"),
                );
                if link.clean().is_none() {
                    ui.colored_label(p.secondary, "Enter a label and a valid HTTPS address.");
                }
            });
        }
        if let Some(n) = remove {
            draft.remove(n);
        }
        if draft.len() < 5 && w::hand(ui.button("Add link")).clicked() {
            draft.push(Link::default());
        }
    }
    pub fn valid(&self) -> bool {
        self.links
            .as_ref()
            .is_none_or(|ls| ls.iter().all(|l| l.clean().is_some()))
    }
    pub fn save(&self, app: &App) {
        if let Some(value) = self.banner {
            app.emit("set-banner-color", json!({"color":value.map(hex)}));
        }
        if let Some(value) = self.gradient {
            app.emit(
                "set-profile-theme",
                json!({"top":value.map(|v|hex(v[0])),"bottom":value.map(|v|hex(v[1]))}),
            );
        }
        if let Some(ls) = &self.links {
            let items = ls.iter().map(Link::clean).collect::<Option<Vec<_>>>();
            if let Some(items) = items {
                let before: Vec<_> = links(&app.identity).filter_map(|l| l.clean()).collect();
                if items != before {
                    app.emit("set-profile-links", json!({"links":items}));
                }
            }
        }
    }
}
pub(super) fn tint_card(ui: &eg::Ui, area: eg::Rect, colors: [C; 2], p: Palette) {
    let [top, bottom] = colors.map(|c| p.card.lerp_to_gamma(c, 0.13));
    let mut mesh = eg::Mesh::default();
    for (pos, c) in [
        (area.left_top(), top),
        (area.right_top(), top),
        (area.right_bottom(), bottom),
        (area.left_bottom(), bottom),
    ] {
        mesh.colored_vertex(pos, c);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
}

pub(super) fn details(ui: &mut eg::Ui, p: Palette, person: &Value) {
    if let Some(badges) = person["badges"].as_array().filter(|b| !b.is_empty()) {
        w::caption(ui, p, "Badges");
        ui.horizontal_wrapped(|ui| {
            for badge in badges.iter().take(40) {
                if let Some(label) = badge["name"].as_str().or(badge["label"].as_str()) {
                    ui.label(w::glyph(i::BADGE_CHECK, 16., p.link));
                    ui.label(bold(preview(label, 50), 12.))
                        .on_hover_text(preview(s(badge, "description"), 200));
                }
            }
        });
    }
    if let Some(date) = birthday(s(person, "birthday")) {
        ui.label(format!("Birthday · {date}"));
    }
    if let Some(history) = person["pastNames"].as_array().filter(|a| !a.is_empty()) {
        let names = history
            .iter()
            .take(5)
            .filter_map(Value::as_str)
            .map(|n| preview(n, 50))
            .collect::<Vec<_>>();
        if !names.is_empty() {
            ui.collapsing("Previous names", |ui| {
                for n in names {
                    ui.label(n);
                }
            });
        }
    }
    for link in links(person).filter_map(|l| l.clean()) {
        let Some(url) = crate::media::external(s(&link, "url")) else {
            continue;
        };
        let Some(host) = url.host_str() else { continue };
        let label = format!("{}  ↗  {host}", s(&link, "label"));
        let response = w::hand(ui.link(label)).on_hover_text(url.as_str());
        if response.clicked() {
            ui.ctx().open_url(eg::OpenUrl::new_tab(url.as_str()));
        }
    }
}
fn birthday(value: &str) -> Option<String> {
    use time::{macros::format_description, Date};
    let full = match value.len() {
        5 => format!("2000-{value}"),
        10 => value.to_owned(),
        _ => return None,
    };
    let date = Date::parse(&full, format_description!("[year]-[month]-[day]")).ok()?;
    let year = if value.len() == 10 {
        format!(" {}", date.year())
    } else {
        String::new()
    };
    Some(format!("{} {}{year}", date.day(), date.month()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a fresh local Haven server with visible profiles"]
    fn profile_colours_and_links_round_trip() {
        use crate::loopback::{feature_room, scratch_room, until};
        let _ = scratch_room("profile");
        let mut editor = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
        let mut reader = feature_room("HAVEN_TEST_SECOND", "clubhouse");
        let id = editor.identity["id"].as_i64().unwrap();
        let colours = [C::from_rgb(60, 44, 122), C::from_rgb(25, 42, 61)];
        let mut style = Style {
            banner: Some(Some(colours[0])),
            gradient: Some(Some(colours)),
            links: Some(vec![Link {
                label: "Artwork".into(),
                url: "https://example.com/art".into(),
            }]),
            ..Default::default()
        };
        let updated = |v: &Value| {
            banner(v) == Some(colours[0])
                && gradient(v) == Some(colours)
                && links(v)
                    .any(|link| link.label == "Artwork" && link.url == "https://example.com/art")
        };
        assert!(style.valid());
        style.save(&editor);
        until(&mut editor, "confirmed colours and link", |a| {
            updated(&a.identity)
        });
        reader.open_profile(id);
        until(&mut reader, "shared colours and link", |a| {
            a.profiles.requested.is_none() && a.profiles.card.as_ref().is_some_and(updated)
        });
        style.banner = Some(None);
        style.gradient = Some(None);
        style.links = Some(vec![]);
        style.save(&editor);
        let empty =
            |v: &Value| banner(v).is_none() && gradient(v).is_none() && links(v).next().is_none();
        until(&mut editor, "cleared profile", |a| empty(&a.identity));
        reader.open_profile(id);
        until(&mut reader, "cleared remote profile", |a| {
            a.profiles.requested.is_none() && a.profiles.card.as_ref().is_some_and(empty)
        });
    }
    #[test]
    fn private_years_stay_private_and_only_safe_links_leave_the_client() {
        assert_eq!(birthday("02-29").as_deref(), Some("29 February"));
        assert_eq!(birthday("1998-01-07").as_deref(), Some("7 January 1998"));
        assert!(birthday("09-31").is_none());
        for raw in [
            "http://example.com",
            "file:///tmp",
            "https://name@example.com",
            "https://example.com/\u{202e}",
            "https://example.com/ab cd",
        ] {
            assert!(Link {
                url: raw.into(),
                label: "Home".into()
            }
            .clean()
            .is_none());
        }
        let item = Link {
            url: "HTTPS://EXAMPLE.com".into(),
            label: " Home ".into(),
        }
        .clean()
        .unwrap();
        assert_eq!(item, json!({"label":"Home","url":"https://example.com/"}));
    }
}

#[test]
fn card_editor_preserves_late_details_and_sends_only_confirmed_changes() {
    use crate::widgets::dialog::harness::Dialog;
    for size in [eg::vec2(520., 480.), eg::vec2(1180., 840.)] {
        let (tx, mut rx) = crate::protocol::commands();
        let mut app = App {
            connected: true,
            tx: Some(tx),
            identity: json!({"id":7,"username":"Example"}),
            ..Default::default()
        };
        app.profiles.card = Some(app.identity.clone());
        app.start_profile_edit();
        let mut ui = Dialog::new(app, size, App::profile_dialog);
        ui.click("Pictures");
        assert!(ui.visible("Choose a picture…"));
        ui.click("Banner");
        ui.click("Links");
        ui.click("Add link");
        assert!(ui.visible("Check links"));
        ui.click("Cancel");
        assert!(rx.try_recv().is_err());
        ui.click("Edit profile and status");
        ui.click("Colours");
        ui.click("Use these colours");
        ui.item.presence("user-profile",&json!({"id":7,"profileLinks":[{"label":"Example","url":"https://example.com/"}],"profileTheme":{"top":"#ffffff","bottom":"#000000"}}));
        ui.click("Links");
        assert!(ui.visible("Example"));
        ui.click("Save changes");
        let (name, value) = rx.try_recv().unwrap();
        assert_eq!(name, "set-profile-theme");
        assert_ne!(value["top"], "#ffffff");
        assert!(rx.try_recv().is_err());
        ui.item
            .presence("profile-theme-updated", &json!({"theme":value}));
        assert_eq!(ui.item.identity["profileTheme"], value);
    }
}

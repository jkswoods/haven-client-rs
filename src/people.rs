//! Server-authoritative member lists. Channel membership is for mentions,
//! never a substitute for a presence event.
mod activity;
mod avatar;
mod border;
mod pictures;
mod style;
use crate::widgets::EditMenu as _;
use crate::{
    chat::preview,
    eg, files, flag, icons as i,
    media::{Load, Viewer},
    motion, rich, s,
    theme::{self, bold, Palette},
    widgets as w, App, C, R,
};
use avatar::Shape;
use serde_json::{json, Value};
use std::{cell::OnceCell, collections::HashMap, sync::mpsc, time::Instant};

#[derive(Default)]
pub struct Profiles {
    members: OnceCell<Members>,
    mode: String,
    dm: HashMap<String, Value>,
    pub card: Option<Value>,
    anchor: Option<eg::Rect>,
    reveal: Option<motion::Reveal>,
    content_height: Option<f32>,
    requested: Option<Instant>,
    pub new_dm: bool,
    pub find: String,
    editing: bool,
    status: String,
    text: String,
    bio: String,
    // No draft until the person makes a choice. A late server response can
    // update an untouched field without overwriting a selection in progress.
    shape: Option<Shape>,
    pending_shape: Option<(Shape, Instant)>,
    upload: Option<pictures::Upload>,
    editor: pictures::Editor,
    style: style::Style,
    manual: activity::Draft,
    activity: activity::Activity,
    note: String,
}
impl Profiles {
    pub fn working(&self) -> bool {
        self.upload.is_some() || self.editor.loading()
    }
}

// A presence update changes many more labels than a scroll or a talking
// indicator. Keep offsets and IDs, never a second copy of member profiles.
const HEADER: f32 = 31.;
const PERSON: f32 = 45.;
#[derive(Default)]
struct Members {
    by_id: HashMap<i64, usize>,
    online: usize,
    sections: Vec<Section>,
    height: f32,
}
struct Section {
    caption: String,
    top: f32,
    start: usize,
    end: usize,
}
impl Section {
    fn bottom(&self) -> f32 {
        self.top + HEADER + (self.end - self.start) as f32 * PERSON
    }
    fn visible(&self, top: f32, bottom: f32) -> std::ops::Range<usize> {
        let index = |y: f32| {
            (self.start + ((y - self.top - HEADER) / PERSON).max(0.) as usize).min(self.end)
        };
        index(top)..index(bottom + PERSON)
    }
}
impl Members {
    fn build(app: &App) -> Self {
        let mut out = Self::default();
        let mut last = None;
        for (index, u) in app.people.iter().enumerate() {
            if let Some(id) = u["id"].as_i64() {
                out.by_id.insert(id, index);
            }
            let label = if app.status_of(u).connected() {
                out.online += 1;
                match s(role(u), "name") {
                    "" | "User" => "Online",
                    other => other,
                }
            } else {
                "Offline"
            };
            if last != Some(label) {
                out.sections.push(Section {
                    caption: preview(label, 25).to_uppercase(),
                    top: out.height,
                    start: index,
                    end: index,
                });
                out.height += HEADER;
                last = Some(label);
            }
            out.sections.last_mut().unwrap().end = index + 1;
            out.height += PERSON;
        }
        for section in &mut out.sections {
            section
                .caption
                .push_str(&format!("   ·   {}", section.end - section.start));
        }
        out
    }
}
#[derive(PartialEq, Eq, Copy, Clone, Debug)]
pub enum Status {
    Online,
    Away,
    Dnd,
    Invisible,
    Offline,
    Unknown,
}
impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Away => "Away",
            Self::Dnd => "Do not disturb",
            Self::Invisible => "Invisible",
            Self::Offline => "Offline",
            Self::Unknown => "Status unavailable",
        }
    }
    fn connected(self) -> bool {
        !matches!(self, Self::Offline | Self::Unknown | Self::Invisible)
    }
    fn color(self, p: Palette) -> C {
        match self {
            Self::Online => p.online,
            Self::Away => p.warning,
            Self::Dnd => p.danger,
            _ => p.offline,
        }
    }
    pub fn paint(self, at: &eg::Painter, center: eg::Pos2, r: f32, p: Palette, back: C) {
        if self == Self::Unknown {
            return;
        }
        at.circle_filled(center, r + 1.8, back);
        at.circle_filled(center, r, self.color(p));
        match self {
            Self::Away => {
                at.circle_filled(center - eg::vec2(r * 0.46, r * 0.46), r * 0.79, back);
            }
            Self::Dnd => {
                at.rect_filled(
                    eg::Rect::from_center_size(center, eg::vec2(1.32 * r, r * 0.42)),
                    2,
                    back,
                );
            }
            Self::Invisible | Self::Offline => {
                at.circle_filled(center, r * 0.48, back);
            }
            _ => {}
        }
    }
}
fn status(u: &Value, own: bool) -> Status {
    let st = s(u, "status");
    if st == "offline" || u["online"] == false || u["online"] == 0 {
        return Status::Offline;
    }
    if st == "invisible" {
        return if own {
            Status::Invisible
        } else {
            Status::Offline
        };
    }
    if !flag(u, "online") && (!own || st.is_empty()) {
        return Status::Unknown;
    }
    match st {
        "away" | "idle" => Status::Away,
        "dnd" => Status::Dnd,
        _ => Status::Online,
    }
}
pub fn display(u: &Value) -> &str {
    u["displayName"]
        .as_str()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| s(u, "username"))
}
pub fn tint(name: &str, p: Palette) -> C {
    let colors = [
        p.accent,
        p.link,
        p.success,
        p.danger,
        if theme::light(p.bg) {
            C::from_rgb(83, 50, 147)
        } else {
            C::from_rgb(171, 153, 242)
        },
        if theme::light(p.bg) {
            C::from_rgb(128, 54, 7)
        } else {
            C::from_rgb(245, 178, 105)
        },
    ];
    colors[name
        .bytes()
        .fold(0usize, |a, c| a.wrapping_mul(31).wrapping_add(c as usize))
        % colors.len()]
}
fn role(user: &Value) -> &Value {
    if user["role"].is_object() {
        &user["role"]
    } else {
        user["roles"]
            .as_array()
            .into_iter()
            .flatten()
            .max_by_key(|v| v["level"].as_i64().unwrap_or(0))
            .unwrap_or(&Value::Null)
    }
}
fn role_color(role: &Value, p: Palette) -> Option<C> {
    let c = theme::color(s(role, "color"))?;
    let lum =
        |c: C| (u32::from(c.r()) * 299 + u32::from(c.g()) * 587 + u32::from(c.b()) * 114) / 1000;
    let diff = lum(c).abs_diff(lum(p.bg));
    if diff >= 74 {
        return Some(c);
    }
    let mix = |a: u8, b: u8| ((u16::from(a) * 5 + u16::from(b) * 4) / 9) as u8;
    Some(C::from_rgb(
        mix(c.r(), p.text.r()),
        mix(c.g(), p.text.g()),
        mix(c.b(), p.text.b()),
    ))
}
fn role_tag(ui: &mut eg::Ui, p: Palette, r: &Value) {
    let color = role_color(r, p).unwrap_or(p.muted);
    eg::Frame::new()
        .fill(p.card)
        .inner_margin(eg::Margin::symmetric(8, 4))
        .corner_radius(6)
        .stroke(w::stroke(p))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                let (rect, _) = ui.allocate_exact_size(eg::Vec2::splat(9.), eg::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.5, color);
                ui.label(bold(preview(s(r, "name"), 36), 12.).color(p.secondary));
                if flag(r, "hiddenOnProfile") {
                    ui.label(w::glyph(i::EYE_OFF, 13., p.muted))
                        .on_hover_text("Hidden on public profiles");
                }
            });
        });
}
// A status-only delta can arrive between choosing a shape and its receipt.
// An omitted portrait is unchanged, while an explicit null removes the photo.
fn with_portrait(mut update: Value, previous: &Value) -> Value {
    if update["id"] == previous["id"] {
        if Shape::record(&update).is_none() {
            if let Some(shape) = Shape::record(previous) {
                shape.set(&mut update);
            }
        }
        if update.get("avatar").is_none() && previous["avatar"].is_string() {
            update["avatar"] = previous["avatar"].clone();
        }
    }
    update
}

fn update_list(list: &mut Vec<Value>, event: &str, data: &Value) {
    if data["visibilityMode"] == "none" {
        list.clear();
        return;
    }
    if event == "online-users" {
        *list = data["users"].as_array().cloned().unwrap_or_default();
    } else {
        let remove = data["remove"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        list.retain(|v| !remove.contains(&v["id"]));
        for next in data["upsert"].as_array().into_iter().flatten() {
            if let Some(u) = list.iter_mut().find(|u| u["id"] == next["id"]) {
                *u = with_portrait(next.clone(), u);
            } else {
                list.push(next.clone())
            }
        }
    }
    list.retain(|v| v["id"].is_i64());
    sort_members(list);
}
fn sort_members(list: &mut [Value]) {
    list.sort_by_cached_key(|u| {
        (
            !status(u, false).connected(),
            std::cmp::Reverse(role(u)["level"].as_i64().unwrap_or_default()),
            s(role(u), "name").to_lowercase(),
            display(u).to_lowercase(),
        )
    });
}
impl App {
    pub fn presence(&mut self, event: &str, data: &Value) {
        self.activity_event(event, data);
        match event {
            "online-users" | "online-users-delta" => {
                let code = s(data, "channelCode");
                if code.is_empty() {
                    return;
                }
                if let Some(ch) = self
                    .channels
                    .iter()
                    .find(|c| c["code"] == code && flag(c, "is_dm"))
                {
                    let target = &ch["dm_target"]["id"];
                    if data["visibilityMode"] == "none"
                        || event == "online-users"
                        || data["remove"]
                            .as_array()
                            .is_some_and(|a| a.contains(target))
                    {
                        self.profiles.dm.remove(code);
                    }
                    if data["visibilityMode"] != "none" {
                        let field = if event == "online-users" {
                            "users"
                        } else {
                            "upsert"
                        };
                        if let Some(u) = data[field]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|v| v["id"] == *target)
                        {
                            let next = with_portrait(
                                u.clone(),
                                self.profiles.dm.get(code).unwrap_or(&ch["dm_target"]),
                            );
                            self.profiles.dm.insert(code.into(), next);
                        }
                    }
                }
                if self.active["code"] != code {
                    return;
                }
                self.profiles.mode = s(data, "visibilityMode").into();
                update_list(&mut self.people, event, data);
                self.profiles.members.take();
                if let Some(me) = self.people.iter().find(|u| u["id"] == self.identity["id"]) {
                    if let Some(shape) = Shape::record(me) {
                        shape.set(&mut self.identity);
                        if self
                            .profiles
                            .pending_shape
                            .is_some_and(|(next, _)| next == shape)
                        {
                            self.profiles.pending_shape = None;
                        }
                    }
                    for key in ["status", "statusText", "displayName", "role", "roles"] {
                        if !me[key].is_null()
                            && !(key == "status"
                                && self.identity["status"] == "invisible"
                                && me[key] == "offline")
                        {
                            self.identity[key] = me[key].clone();
                        }
                    }
                }
                if let Some(card) = &mut self.profiles.card {
                    if let Some(next) = self.people.iter().find(|u| u["id"] == card["id"]) {
                        if let Some(shape) = Shape::record(next) {
                            shape.set(card);
                        }
                        for key in [
                            "online",
                            "status",
                            "statusText",
                            "avatar",
                            "activity",
                            "birthday",
                            "border",
                            "borderTransform",
                        ] {
                            if key == "avatar" && next.get(key).is_none() {
                                continue;
                            }
                            card[key] = next[key].clone()
                        }
                    } else {
                        card["online"] = Value::Null;
                        card["status"] = Value::Null;
                        card["activity"] = Value::Null;
                    }
                }
            }
            "user-profile"
                if data["id"].is_number()
                    && self
                        .profiles
                        .card
                        .as_ref()
                        .is_some_and(|u| u["id"] == data["id"]) =>
            {
                self.profiles.requested = None;
                let card = with_portrait(data.clone(), self.profiles.card.as_ref().unwrap());
                if data["id"] == self.identity["id"] {
                    // Settings can open the editor while this request is in flight.
                    // Fill untouched controls without replacing a local draft.
                    for (field, draft) in [
                        ("status", &mut self.profiles.status),
                        ("statusText", &mut self.profiles.text),
                        ("bio", &mut self.profiles.bio),
                    ] {
                        if let Some(value) = data[field].as_str() {
                            if self.profiles.editing && draft == s(&self.identity, field) {
                                *draft = value.to_owned();
                            }
                            self.identity[field] = data[field].clone();
                        }
                    }
                    for key in [
                        "avatar",
                        "banner",
                        "bannerColor",
                        "border",
                        "borderTransform",
                        "profileLinks",
                        "profileTheme",
                    ] {
                        if let Some(value) = data.get(key) {
                            self.identity[key] = value.clone();
                        }
                    }
                }
                if Shape::record(data).is_some() {
                    self.confirm_shape(data);
                }
                self.profiles.card = Some(card);
            }
            "avatar-shape-updated" => self.confirm_shape(data),
            "banner-color-updated" | "profile-theme-updated" | "profile-links-updated"
                if self.identity["id"].is_i64() =>
            {
                let (key, reply) = match event {
                    "banner-color-updated" => ("bannerColor", "color"),
                    "profile-theme-updated" => ("profileTheme", "theme"),
                    _ => ("profileLinks", "links"),
                };
                if let Some(value) = data.get(reply) {
                    self.identity[key] = value.clone();
                    if let Some(card) = self
                        .profiles
                        .card
                        .as_mut()
                        .filter(|v| v["id"] == self.identity["id"])
                    {
                        card[key] = value.clone();
                    }
                }
            }
            "status-updated" | "bio-updated" => {
                let own = &self.identity["id"].clone();
                for u in std::iter::once(&mut self.identity)
                    .chain(self.people.iter_mut())
                    .chain(self.profiles.card.iter_mut())
                    .filter(|v| v["id"] == *own)
                {
                    match event {
                        "bio-updated" => u["bio"] = data["bio"].clone(),
                        _ => {
                            u["status"] = data["status"].clone();
                            u["statusText"] = data["statusText"].clone();
                        }
                    }
                }
                if event == "status-updated" {
                    sort_members(&mut self.people);
                    self.profiles.members.take();
                }
            }
            _ => {}
        }
    }
    pub fn reset_profile(&mut self) {
        self.profiles.members.take();
        self.profiles.mode.clear();
        self.profiles.card = None;
        self.profiles.new_dm = false;
        self.profiles.editing = false;
    }
    fn member_index(&self) -> &Members {
        self.profiles.members.get_or_init(|| Members::build(self))
    }
    pub fn person(&self, id: &Value) -> Option<&Value> {
        let key = id.as_i64()?;
        self.member_index()
            .by_id
            .get(&key)
            .and_then(|i| self.people.get(*i))
            .filter(|u| u["id"] == key)
            .or_else(|| (&self.identity["id"] == id).then_some(&self.identity))
    }
    pub fn online(&self) -> usize {
        self.member_index().online
    }
    pub fn dm_person<'a>(&'a self, ch: &'a Value) -> &'a Value {
        self.profiles
            .dm
            .get(s(ch, "code"))
            .or_else(|| self.person(&ch["dm_target"]["id"]))
            .unwrap_or(&ch["dm_target"])
    }
    pub fn status_of(&self, u: &Value) -> Status {
        status(u, u["id"] == self.identity["id"])
    }
    pub fn name_color(&self, id: &Value, p: Palette) -> C {
        self.person(id)
            .filter(|u| role(u)["level"].as_i64().unwrap_or(2) > 1)
            .and_then(|u| role_color(role(u), p))
            .unwrap_or(if *id == self.identity["id"] {
                p.accent
            } else {
                p.text
            })
    }
    pub fn profile_at(&mut self, id: i64, anchor: eg::Rect) {
        self.open_profile(id);
        self.profiles.anchor = Some(anchor);
    }
    pub fn open_profile(&mut self, id: i64) {
        if self.prefs.streamer {
            return;
        }
        self.profiles.anchor = None;
        self.profiles.reveal = None;
        self.profiles.content_height = None;
        if id <= 0 {
            return;
        }
        let mut card = self
            .person(&json!(id))
            .cloned()
            .unwrap_or_else(|| json!({"id":id}));
        if self.identity["id"] == id {
            card = self.identity.clone();
        }
        self.profiles.card = Some(card);
        self.profiles.reveal = Some(motion::Reveal::open());
        self.profiles.requested = Some(Instant::now());
        self.profiles.note.clear();
        self.profiles.editing = false;
        self.emit("get-user-profile", json!({"userId":id}))
    }
    pub(crate) fn start_profile_edit(&mut self) {
        if self.prefs.streamer
            || !self
                .profiles
                .card
                .as_ref()
                .is_some_and(|u| u["id"].is_i64() && u["id"] == self.identity["id"])
        {
            return;
        }
        self.profiles.editing = true;
        self.profiles.text = s(&self.identity, "statusText").to_owned();
        self.profiles.status = s(&self.identity, "status").to_owned();
        self.profiles.bio = s(&self.identity, "bio").to_owned();
        self.profiles.shape = None;
        self.profiles.style = Default::default();
        self.profiles.editor = Default::default();
        self.profiles.manual = Default::default();
    }
    pub fn start_dm(&mut self, id: i64) {
        if self.guest() || id <= 0 {
            return;
        }
        self.profiles.card = None;
        self.profiles.new_dm = false;
        self.nav.selected = 1;
        if let Some(ch) = self
            .channels
            .iter()
            .find(|v| flag(v, "is_dm") && !flag(v, "is_group") && v["dm_target"]["id"] == id)
        {
            self.select(ch.clone());
            self.nav.composer_focus = true;
        } else {
            self.nav.dm_request = Some(id);
            self.emit("start-dm", json!({"targetUserId":id}));
        }
    }

    pub fn avatar_at(
        &self,
        ui: &eg::Ui,
        p: Palette,
        u: &Value,
        rect: eg::Rect,
        back: C,
        presence: bool,
    ) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        let size = if rect.width() > 52. { 384 } else { 128 };
        let photo = self.profile_picture(ui.ctx(), s(u, "avatar"), size);
        self.draw_avatar(ui, p, u, rect, self.avatar_shape(u), photo.as_ref());
        if presence {
            self.paint_presence(ui, p, u, rect, back);
        }
    }
    fn paint_presence(&self, ui: &eg::Ui, p: Palette, u: &Value, rect: eg::Rect, back: C) {
        let size = rect.width();
        let at = rect.center() + eg::Vec2::splat(size * 0.36);
        self.status_of(u)
            .paint(ui.painter(), at, (size * 0.15).clamp(3., 9.), p, back);
    }
    fn draw_avatar(
        &self,
        ui: &eg::Ui,
        p: Palette,
        u: &Value,
        rect: eg::Rect,
        shape: Shape,
        photo: Option<&eg::TextureHandle>,
    ) {
        let name = display(u);
        let size = rect.width();
        let color = tint(name, p);
        if let Some(tex) = photo {
            shape.portrait(ui.painter(), rect, tex);
        } else {
            shape.fill(ui.painter(), rect, color.gamma_multiply(0.20));
            let initial = name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            ui.painter().text(
                rect.center(),
                eg::Align2::CENTER_CENTER,
                initial,
                eg::FontId::new(size * 0.42, eg::FontFamily::Name("Semibold".into())),
                color,
            );
        }
        if let Some(tex) = self.profile_picture(ui.ctx(), s(u, "border"), 180) {
            border::paint(
                ui.painter(),
                rect.expand(size * 0.08),
                &tex,
                &u["borderTransform"],
            );
        }
    }
    pub fn profile_picture(
        &self,
        ctx: &eg::Context,
        path: &str,
        size: u32,
    ) -> Option<eg::TextureHandle> {
        if path.is_empty() {
            return None;
        }
        let file = files::parse_at(path, &self.host)?;
        if file.encrypted {
            return None;
        }
        if let Load::Ready(tex) = self.media.image(ctx, &file.path, None, size, true) {
            Some(tex)
        } else {
            None
        }
    }
    pub fn member_list(&self, ui: &mut eg::Ui, p: Palette) -> Option<(i64, eg::Rect)> {
        if self.people.is_empty() {
            ui.colored_label(
                p.muted,
                if self.profiles.mode == "none" {
                    "Member list hidden"
                } else if self.profiles.mode.is_empty() {
                    "Waiting for members…"
                } else {
                    "No visible members"
                },
            );
            return None;
        }
        let mut chosen = None;
        let index = self.member_index();
        let (_, bounds) = ui.allocate_space(eg::vec2(ui.available_width(), index.height));
        let top = ui.clip_rect().top() - bounds.top();
        let bottom = ui.clip_rect().bottom() - bounds.top();
        let start = index.sections.partition_point(|s| s.bottom() <= top);
        for section in index.sections[start..]
            .iter()
            .take_while(|s| s.top < bottom)
        {
            if section.top + HEADER > top {
                let pos = bounds.left_top() + eg::vec2(0., section.top + 9.);
                let rect = eg::Rect::from_min_size(pos, eg::vec2(bounds.width(), 20.));
                ui.painter_at(rect).text(
                    pos,
                    eg::Align2::LEFT_TOP,
                    &section.caption,
                    eg::FontId::new(11., eg::FontFamily::Name("Semibold".into())),
                    p.muted,
                );
            }
            for n in section.visible(top, bottom) {
                let u = &self.people[n];
                let st = self.status_of(u);
                let name = display(u);
                let y = section.top + HEADER + (n - section.start) as f32 * PERSON;
                let rect = eg::Rect::from_min_size(
                    bounds.left_top() + eg::vec2(0., y),
                    eg::vec2(bounds.width(), PERSON - 2.),
                );
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let r = ui.interact(
                    rect,
                    ui.make_persistent_id(("member", u["id"].as_i64())),
                    eg::Sense::click(),
                );
                let back = if r.hovered() || r.has_focus() {
                    p.hover
                } else {
                    p.nav
                };
                ui.painter().rect_filled(rect, 7, back);
                let face = eg::Rect::from_center_size(
                    rect.left_center() + eg::vec2(22., 0.),
                    eg::Vec2::splat(32.),
                );
                self.avatar_at(ui, p, u, face, back, true);
                let mut line = if st.connected() {
                    s(u, "statusText")
                } else {
                    ""
                };
                if line.is_empty() && st.connected() {
                    line = activity::name(u)
                }
                if line.is_empty() && matches!(st, Status::Away | Status::Dnd | Status::Invisible) {
                    line = st.label()
                }
                let fg = if st.connected() || r.hovered() {
                    self.name_color(&u["id"], p)
                } else {
                    p.muted
                };
                let x = rect.left() + 49.;
                let y = rect.center().y;
                let painter = ui.painter_at(rect.shrink(2.));
                let name_rect = painter.text(
                    eg::pos2(x, if line.is_empty() { y } else { y - 8. }),
                    eg::Align2::LEFT_CENTER,
                    preview(name, 32),
                    eg::FontId::new(14., eg::FontFamily::Name("Semibold".into())),
                    fg,
                );
                if flag(u, "bot") {
                    w::icon(
                        &painter,
                        name_rect.right_center() + eg::vec2(11., 0.),
                        i::BOT,
                        14.,
                        p.link,
                    );
                }
                if !line.is_empty() {
                    painter.text(
                        eg::pos2(x, y + 9.),
                        eg::Align2::LEFT_CENTER,
                        preview(line, 34),
                        eg::FontId::proportional(12.),
                        p.muted,
                    );
                }
                if r.secondary_clicked() || r.context_menu_opened() {
                    r.context_menu(|ui| {
                        if w::hand(ui.button("View profile")).clicked() {
                            chosen = u["id"].as_i64().map(|id| (id, rect));
                            ui.close();
                        }
                        if w::hand(ui.button("Copy name")).clicked() {
                            ui.ctx().copy_text(name.to_owned());
                            ui.close();
                        }
                    });
                }
                if w::hand(r)
                    .on_hover_text(format!("{name} · {}", st.label()))
                    .clicked()
                {
                    chosen = u["id"].as_i64().map(|id| (id, rect))
                }
            }
        }
        chosen
    }
    pub fn profile_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(u) = self.profiles.card.clone() else {
            return;
        };
        let own = u["id"] == self.identity["id"];
        let Some(id) = u["id"].as_i64() else { return };
        let mut close = false;
        let mut show_keys = false;
        let mut message = false;
        let mut zoom = None;
        let screen = ctx.content_rect().shrink(10.);
        let frame = w::panel(p)
            .inner_margin(14)
            .corner_radius(14)
            .shadow(eg::epaint::Shadow {
                offset: [0, 6],
                blur: 22,
                spread: 2,
                color: C::from_black_alpha(85),
            });
        let margin = frame.total_margin().sum();
        let available = (screen.height() - margin.y).max(1.);
        let previous = self
            .profiles
            .content_height
            .unwrap_or(if own { 460. } else { 340. });
        let anchor = self.profiles.anchor;
        let rect = card_rect(
            screen,
            anchor,
            eg::vec2(346. + margin.x, previous + margin.y),
        );
        let width = (rect.width() - margin.x).max(1.);
        let area_id = eg::Id::new(("profile", self.session_id, id));
        let closing = self
            .profiles
            .reveal
            .as_ref()
            .is_some_and(motion::Reveal::closing);
        let reveal = self
            .profiles
            .reveal
            .as_ref()
            .map_or(1., |r| r.amount(ctx, motion::PANEL, motion::TAP));
        if closing && reveal <= 0. {
            self.profiles.card = None;
            self.profiles.reveal = None;
            return;
        }
        let area = eg::Area::new(area_id)
            .kind(eg::UiKind::Popup)
            .fade_in(false)
            .order(eg::Order::Foreground)
            .sense(eg::Sense::hover())
            .movable(false)
            .fixed_pos(rect.min)
            .default_size(rect.size())
            .constrain_to(screen);
        let modal = eg::Modal::new(area_id)
            .backdrop_color(C::TRANSPARENT)
            .area(area)
            .frame(frame.multiply_with_opacity(reveal))
            .show(ctx, |ui| {
                ui.multiply_opacity(reveal);
                if closing {
                    ui.disable();
                }
                ui.set_width(width);
                let editing = own && self.profiles.editing;
                if !self.prefs.reading.contrast {
                    let colours = if editing {
                        self.profiles.style.gradient(&u)
                    } else {
                        style::gradient(&u)
                    };
                    if let Some(colors) = colours {
                        let bounds = eg::Rect::from_min_size(
                            ui.cursor().min,
                            eg::vec2(width, previous.min(available)),
                        );
                        style::tint_card(ui, bounds.expand(8.), colors, p);
                    }
                }
                let compact = editing && available < 550.;
                let actions = editing && self.retry.is_none();
                if compact {
                    ui.spacing_mut().item_spacing.y = 5.;
                }
                let footer = if actions {
                    37. + ui.spacing().item_spacing.y
                } else {
                    0.
                };
                let page = self.profiles.style.page;
                let mut content = |ui: &mut eg::Ui| {
                    ui.set_width(width);
                    let (rect, _) = ui.allocate_exact_size(
                        eg::vec2(ui.available_width(), if compact { 62. } else { 92. }),
                        eg::Sense::hover(),
                    );
                    if compact {
                        let mut info = w::dialog::region(
                            ui,
                            eg::Rect::from_min_max(
                                rect.min + eg::vec2(68., 8.),
                                rect.max - eg::vec2(42., 0.),
                            ),
                            "editor-heading",
                        );
                        info.spacing_mut().item_spacing.y = 2.;
                        info.add(eg::Label::new(bold(display(&u), 18.).color(p.text)).truncate());
                        info.add(
                            eg::Label::new(
                                R::new(format!("@{}", s(&u, "username")))
                                    .size(13.)
                                    .color(p.secondary),
                            )
                            .truncate(),
                        );
                    } else if let Some(tex) = self.profile_picture(ctx, s(&u, "banner"), 820) {
                        w::picture(ui.painter(), rect, &tex, 11);
                    } else {
                        let color = (if editing {
                            self.profiles.style.banner(&u)
                        } else {
                            style::banner(&u)
                        })
                        .or_else(|| role_color(role(&u), p))
                        .unwrap_or_else(|| tint(display(&u), p));
                        ui.painter()
                            .rect_filled(rect, 11, color.gamma_multiply(0.45));
                    }
                    let at = if compact {
                        rect.right_center() - eg::vec2(17., 0.)
                    } else {
                        rect.right_top() + eg::vec2(-19., 19.)
                    };
                    let r = ui.interact(
                        eg::Rect::from_center_size(at, eg::Vec2::splat(30.)),
                        ui.id().with("close"),
                        eg::Sense::click(),
                    );
                    ui.painter().circle_filled(
                        at,
                        14.,
                        C::from_black_alpha(if r.hovered() { 195 } else { 130 }),
                    );
                    w::icon(ui.painter(), at, i::X, 17., C::WHITE);
                    r.widget_info(|| {
                        eg::WidgetInfo::labeled(
                            eg::WidgetType::Button,
                            r.enabled(),
                            "Close profile",
                        )
                    });
                    close = w::hand(r).on_hover_text("Close profile").clicked();
                    let face = if compact {
                        eg::Rect::from_center_size(
                            rect.left_center() + eg::vec2(28., 0.),
                            eg::Vec2::splat(52.),
                        )
                    } else {
                        eg::Rect::from_center_size(
                            rect.left_bottom() + eg::vec2(51., 0.),
                            eg::Vec2::splat(77.),
                        )
                    };
                    let shape = if editing {
                        self.edit_shape()
                    } else {
                        self.avatar_shape(&u)
                    };
                    shape.fill(ui.painter(), face.expand(4.5), p.bg);
                    // The header, picker and zoom share one texture at both window sizes.
                    let picture = self.profile_picture(ctx, s(&u, "avatar"), 384);
                    self.draw_avatar(ui, p, &u, face, shape, picture.as_ref());
                    if !editing {
                        self.paint_presence(ui, p, &u, face, p.bg);
                    }
                    if let Some(tex) = &picture {
                        let r = ui
                            .interact(face, ui.id().with("photo"), eg::Sense::click())
                            .on_hover_cursor(eg::CursorIcon::ZoomIn);
                        if r.clicked() {
                            zoom =
                                Some((tex.clone(), motion::Photo::from_tile(ui, face, Some(r.id))))
                        }
                    }
                    if !compact {
                        ui.add_space(33.);
                        ui.label(bold(display(&u), 21.).color(p.text));
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                R::new(format!("@{}", s(&u, "username")))
                                    .size(13.)
                                    .color(p.secondary),
                            );
                            ui.label(R::new(self.status_of(&u).label()).size(13.).color(p.muted));
                        });
                    }
                    if self
                        .profiles
                        .requested
                        .is_some_and(|t| t.elapsed().as_secs() > 6)
                        && w::hand(ui.button("Retry profile")).clicked()
                    {
                        self.profiles.requested = Some(Instant::now());
                        self.emit("get-user-profile", json!({"userId":id}));
                    }
                    if editing {
                        self.edit_profile(ui, p, shape, picture.as_ref());
                    } else {
                        if !s(&u, "statusText").is_empty() {
                            rich::show(ui, &self.media, s(&u, "statusText"), p, 14.);
                        }
                        if self.status_of(&u).connected() {
                            activity::view(ui, p, &u);
                        }
                        if own {
                            self.stop_activity_button(ui);
                        }
                        if !s(&u, "bio").is_empty() {
                            ui.add_space(4.);
                            w::caption(ui, p, "About");
                            rich::show(ui, &self.media, s(&u, "bio"), p, 14.);
                        }
                        if let Some(roles) = u["roles"].as_array().filter(|a| !a.is_empty()) {
                            ui.add_space(5.);
                            w::caption(ui, p, "Roles");
                            ui.horizontal_wrapped(|ui| {
                                for r in roles {
                                    role_tag(ui, p, r)
                                }
                            });
                        }
                        style::details(ui, p, &u);
                        if let Some(date) = s(&u, "createdAt").get(..10) {
                            ui.colored_label(p.muted, format!("Member since {date}"));
                        }
                        ui.add_space(8.);
                        if own {
                            if w::labeled(
                                ui,
                                p,
                                i::USER_ROUND_PEN,
                                "Edit profile and status",
                                true,
                                ui.available_width(),
                                39.,
                            )
                            .clicked()
                            {
                                self.start_profile_edit();
                            }
                            if !self.guest()
                                && w::labeled(
                                    ui,
                                    p,
                                    i::LOCK_KEYHOLE,
                                    "Direct message keys",
                                    false,
                                    ui.available_width(),
                                    36.,
                                )
                                .clicked()
                            {
                                show_keys = true;
                            }
                        }
                        if !self.guest()
                            && !flag(&u, "isGuest")
                            && !flag(&u, "is_guest")
                            && w::labeled(
                                ui,
                                p,
                                i::MESSAGE_CIRCLE,
                                if own { "Message yourself" } else { "Message" },
                                !own,
                                ui.available_width(),
                                39.,
                            )
                            .clicked()
                        {
                            message = true
                        }
                        if !own {
                            self.person_mute_button(ui, id);
                        }
                    }
                    if !self.profiles.note.is_empty() {
                        ui.colored_label(p.secondary, &self.profiles.note);
                    }
                };
                // Let short profiles expand in full. Use a scroll container only
                // when the measured content cannot fit anywhere on this screen.
                let height = if previous > available {
                    eg::ScrollArea::vertical()
                        .id_salt(("overflow", id, editing, page))
                        .max_height((available - footer).max(1.))
                        .auto_shrink([false, true])
                        .show(ui, content)
                        .content_size
                        .y
                } else {
                    ui.vertical(|ui| content(ui)).response.rect.height()
                };
                if actions {
                    self.profile_actions(ui, p);
                }
                height + footer
            });
        let height = modal.inner;
        if reveal < 1. {
            // Paint towards the side nearest the avatar. Keep measurement,
            // scroll limits and all interactions in their final coordinates.
            let card = modal.response.rect;
            let pivot = anchor.map_or(card.center(), |a| card.clamp(a.center()));
            ctx.transform_layer_shapes(
                modal.response.layer_id,
                motion::around(pivot, 0.92 + 0.08 * reveal),
            );
        }
        self.profiles.content_height = Some(height);
        if (height - previous).abs() > 0.5 {
            ctx.request_discard("Place the complete profile beside its source");
        }
        if show_keys {
            self.profiles.card = None;
            self.dm.show(&self.active);
        } else if (modal.should_close() || close)
            && !self
                .profiles
                .reveal
                .as_mut()
                .is_some_and(|r| r.reverse(ctx, reveal))
        {
            self.profiles.card = None;
            self.profiles.reveal = None;
        }
        if message {
            self.start_dm(id)
        }
        if let Some((tex, motion)) = zoom {
            self.media.viewer = Some(Viewer {
                motion,
                slides: vec![crate::media::Slide::Ready(tex, None)],
                current: 0,
                zoom: 1.,
                pan: eg::Vec2::ZERO,
            })
        }
    }

    fn edit_shape(&self) -> Shape {
        self.profiles
            .shape
            .unwrap_or_else(|| self.avatar_shape(&self.identity))
    }
    fn edit_profile(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        current: Shape,
        picture: Option<&eg::TextureHandle>,
    ) {
        if self.retry.is_some() {
            ui.label("Reconnect to edit your profile.");
            return;
        }
        self.profiles.style.tabs(ui, p);
        use style::Page;
        match self.profiles.style.page {
            Page::About => {}
            Page::Pictures => return self.picture_panel(ui, p, picture),
            Page::Colours => return self.profiles.style.colours(ui, p, &self.identity),
            Page::Links => {
                return self.profiles.style.edit_links(
                    ui,
                    p,
                    &self.identity,
                    self.profiles.requested.is_none(),
                )
            }
            Page::Activity => return self.edit_activity(ui, p),
        }
        let q = &mut self.profiles;
        let w = ui.available_width();
        let selected = current.picker(ui, p, picture);
        if selected != current {
            q.shape = Some(selected);
        }
        w::caption(ui, p, "Status");
        ui.horizontal_wrapped(|ui| {
            for (key, st) in [
                ("online", Status::Online),
                ("away", Status::Away),
                ("dnd", Status::Dnd),
                ("invisible", Status::Invisible),
            ] {
                if w::hand(ui.selectable_label(key == q.status, st.label())).clicked() {
                    q.status = key.to_string();
                }
            }
        });
        ui.edit(
            eg::TextEdit::singleline(&mut q.text)
                .char_limit(128)
                .desired_width(w - 16.)
                .hint_text("Set a custom status")
                .margin(8),
        );
        w::caption(ui, p, "About");
        ui.edit(
            eg::TextEdit::multiline(&mut q.bio)
                .char_limit(190)
                .desired_width(w - 16.)
                .desired_rows(2)
                .margin(8),
        );
    }
    fn profile_actions(&mut self, ui: &mut eg::Ui, p: Palette) {
        let q = &mut self.profiles;
        let w = ui.available_width();
        let mut save = false;
        let ready = q.style.valid() && q.editor.allowed(self.access_rights.has("upload_files"));
        ui.horizontal(|ui| {
            if w::labeled(ui, p, i::X, "Cancel", false, (w - 8.) * 0.42, 37.).clicked() {
                q.editing = false;
            }
            ui.add_enabled_ui(ready, |ui| {
                save = w::labeled(
                    ui,
                    p,
                    i::CHECK,
                    if !q.style.valid() {
                        "Check links"
                    } else {
                        "Save changes"
                    },
                    true,
                    (w - 8.) * 0.58,
                    37.,
                )
                .clicked();
            });
        });
        if save && ready && self.connected && self.retry.is_none() && !self.prefs.streamer {
            q.editing = false;
            self.save_picture();
            self.save_activity();
            self.profiles.style.save(self);
            let q = &self.profiles;
            if q.status != s(&self.identity, "status") || q.text != s(&self.identity, "statusText")
            {
                self.emit("set-status", json!({"status":q.status,"statusText":q.text}));
            }
            if q.bio != s(&self.identity, "bio") {
                self.emit("set-bio", json!({"bio":q.bio}));
            }
            if let Some(shape) = q.shape {
                self.save_shape(ui.ctx(), shape);
            }
        }
    }
    pub(crate) fn new_dm_dialog(&mut self, ctx: &eg::Context, p: Palette) -> Option<i64> {
        if !self.profiles.new_dm || self.guest() {
            return None;
        }
        let mut chosen = None;
        let modal = eg::Modal::new("new-dm".into())
            .frame(w::panel(p))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 75.).clamp(280., 368.));
                ui.horizontal(|ui| {
                    ui.label(bold("New message", 19.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if w::tool(ui, p, i::X, "Close", false).clicked() {
                            self.profiles.new_dm = false
                        }
                    });
                });
                let r = ui.edit(
                    eg::TextEdit::singleline(&mut self.profiles.find)
                        .hint_text("Find a person")
                        .desired_width(ui.available_width() - 18.)
                        .margin(9),
                );
                if !r.has_focus() {
                    r.request_focus()
                }
                let filter = self.profiles.find.trim().to_lowercase();
                let mut users = std::collections::BTreeMap::new();
                for u in self
                    .nav
                    .mentions
                    .iter()
                    .chain(
                        self.channels
                            .iter()
                            .filter(|v| flag(v, "is_dm") && !flag(v, "is_group"))
                            .map(|v| &v["dm_target"]),
                    )
                    .chain(self.people.iter())
                    .chain(std::iter::once(&self.identity))
                {
                    if let Some(id) = u["id"].as_i64() {
                        users.insert(id, u);
                    }
                }
                let mut users = users
                    .into_iter()
                    .filter(|(_, u)| {
                        display(u).to_lowercase().contains(&filter)
                            || s(u, "username").to_lowercase().contains(&filter)
                    })
                    .collect::<Vec<_>>();
                users.sort_by_cached_key(|(_, u)| display(u).to_lowercase());
                w::caption(ui, p, "This channel and existing contacts");
                if users.is_empty() {
                    ui.colored_label(
                        p.muted,
                        "No matches. Open a shared channel to find someone.",
                    );
                }
                let enter = ui.input(|k| k.key_pressed(eg::Key::Enter));
                eg::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 220.).clamp(120., 330.))
                    .show(ui, |ui| {
                        for (index, (id, u)) in users.into_iter().enumerate() {
                            let (rect, r) = ui.allocate_exact_size(
                                eg::vec2(ui.available_width(), 39.),
                                eg::Sense::click(),
                            );
                            if r.hovered() {
                                ui.painter().rect_filled(rect, 8, p.hover);
                            }
                            self.avatar_at(
                                ui,
                                p,
                                u,
                                eg::Rect::from_center_size(
                                    rect.left_center() + eg::vec2(20., 0.),
                                    eg::Vec2::splat(30.),
                                ),
                                p.bg,
                                true,
                            );
                            ui.painter_at(rect).text(
                                rect.left_center() + eg::vec2(48., 0.),
                                eg::Align2::LEFT_CENTER,
                                display(u),
                                eg::FontId::proportional(15.),
                                p.text,
                            );
                            if w::hand(r).clicked() || (enter && index == 0) {
                                chosen = Some(id)
                            }
                        }
                    });
            });
        if modal.should_close() {
            self.profiles.new_dm = false
        }
        if let Some(id) = chosen {
            self.start_dm(id)
        }
        chosen
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn statuses_are_authoritative() {
        let mut a = App {
            active: json!({"code":"a"}),
            identity: json!({"id":4}),
            ..Default::default()
        };
        a.presence("online-users",&json!({"channelCode":"a","visibilityMode":"all","users":[
            {"id":1,"online":false,"status":"online"},{"id":2,"online":true,"status":"away"},
            {"id":3,"online":true,"status":"invisible"},{"id":4,"online":true,"status":"invisible"}
        ]}));
        assert_eq!(a.online(), 1);
        assert_eq!(a.status_of(a.person(&json!(3)).unwrap()), Status::Offline);
        assert_eq!(a.status_of(a.person(&json!(4)).unwrap()), Status::Invisible);
        a.presence(
            "online-users-delta",
            &json!({"channelCode":"b","remove":[1,2]}),
        );
        assert_eq!(a.people.len(), 4);
        a.presence("online-users-delta",&json!({"channelCode":"a","visibilityMode":"all","remove":[2],"upsert":[{"id":1,"online":true,"status":"dnd","role":{"name":"Moderator","level":10}}]}));
        assert_eq!(a.online(), 1);
        assert_eq!(a.people.len(), 3);
        assert_eq!(role(&a.people[0])["name"], "Moderator");
        a.presence(
            "online-users",
            &json!({"channelCode":"a","visibilityMode":"none","users":[{"id":5,"online":true}]}),
        );
        assert!(a.people.is_empty());
        assert_eq!(status(&json!({"status":"online"}), false), Status::Unknown);
    }
}

/// Choose the closest clear side of a member row or message avatar. Near
/// bottom edges, move the card up before considering a smaller viewport.
fn card_rect(screen: eg::Rect, anchor: Option<eg::Rect>, desired: eg::Vec2) -> eg::Rect {
    let mut size = desired.min(screen.size());
    let Some(source) = anchor else {
        return eg::Rect::from_center_size(screen.center(), size);
    };
    let gap = 9.;
    let left = source.left() - screen.left() - gap;
    let right = screen.right() - source.right() - gap;
    let side = left.max(right);
    let mut pos = source.left_top();
    if side >= size.x.min(300.) {
        size.x = size.x.min(side);
        pos.x = if right >= left {
            source.right() + gap
        } else {
            source.left() - gap - size.x
        };
        pos.y = source.center().y - 42.;
    } else {
        pos.x = source.center().x - size.x / 2.;
        pos.y = if screen.bottom() - source.bottom() >= source.top() - screen.top() {
            source.bottom() + gap
        } else {
            source.top() - gap - size.y
        };
    }
    eg::Rect::from_min_size(pos.clamp(screen.min, screen.max - size), size)
}

#[test]
fn dismissing_a_profile_reverses_once_and_reduced_motion_closes_immediately() {
    let ctx = eg::Context::default();
    theme::fonts(&ctx);
    let mut app = App::default();
    let anchor = eg::Rect::from_center_size(eg::pos2(38., 148.), eg::Vec2::splat(36.));
    let paint = |app: &mut App, escape: bool| {
        let mut input = eg::RawInput::default();
        if escape {
            for pressed in [true, false] {
                input.events.push(eg::Event::Key {
                    key: eg::Key::Escape,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Default::default(),
                });
            }
        }
        let _ = ctx.run_ui(input, |_| app.profile_dialog(&ctx, Palette::default()));
    };
    app.profile_at(3, anchor);
    paint(&mut app, false);
    paint(&mut app, false);
    paint(&mut app, true);
    assert!(app.profiles.reveal.as_ref().unwrap().closing());
    assert_eq!(app.profiles.anchor, Some(anchor));
    app.profile_at(4, anchor);
    assert!(!app.profiles.reveal.as_ref().unwrap().closing());
    motion::set_reduced(&ctx);
    paint(&mut app, false);
    paint(&mut app, false);
    paint(&mut app, true);
    assert!(app.profiles.card.is_none());
}

#[test]
fn cards_follow_the_clicked_row_and_use_the_full_height() {
    let screen = eg::Rect::from_min_size(eg::pos2(10., 10.), eg::vec2(1220., 790.));
    let size = eg::vec2(376., 740.);
    for (x, y) in [(1020., 150.), (90., 740.), (385., 280.), (1000., 761.)] {
        let row = eg::Rect::from_min_size(eg::pos2(x, y), eg::vec2(190., 33.));
        let card = card_rect(screen, Some(row), size);
        assert!(screen.contains_rect(card));
        assert!(!card.intersects(row));
        assert_eq!(card.height(), 740.);
        assert_eq!(card.right() < row.left(), x > 800.);
    }
    let row = eg::Rect::from_center_size(screen.center(), eg::vec2(122., 31.));
    let tall = card_rect(screen, Some(row), eg::vec2(376., 2048.));
    assert_eq!(tall.height(), screen.height());
    let small = eg::Rect::from_min_size(eg::Pos2::ZERO, eg::vec2(500., 460.));
    let top = eg::Rect::from_min_size(eg::pos2(80., 10.), eg::vec2(300., 30.));
    let card = card_rect(small, Some(top), eg::vec2(376., 380.));
    assert!(small.contains_rect(card) && card.top() > top.bottom());
}

#[test]
fn scrolling_a_large_member_list_visits_only_the_visible_members() {
    let mut app = App {
        identity: json!({"id":1}),
        active: json!({"code":"test"}),
        ..App::default()
    };
    let users = (1..=1500)
        .map(|n| json!({"id":n,"username":"test","online":true}))
        .collect::<Vec<_>>();
    app.presence("online-users", &json!({"channelCode":"test","users":users}));
    let idx = app.member_index();
    assert_eq!(idx.sections.len(), 1);
    assert_eq!(idx.sections[0].visible(2400., 3200.).len(), 19);
    assert_eq!(
        idx.sections[0].visible(idx.height - 50., idx.height).last(),
        Some(1499)
    );
    app.presence("online-users-delta",&json!({"channelCode":"test","remove":[1498],"upsert":[{"id":1500,"username":"changed","online":false}]}));
    assert_eq!(app.online(), 1498);
    assert_eq!(app.member_index().sections.len(), 2);
    assert!(app.person(&json!(1498)).is_none());
    assert_eq!(display(app.person(&json!(1500)).unwrap()), "changed");
    app.select(json!({"code":"elsewhere"}));
    assert_eq!(app.online(), 0);
}

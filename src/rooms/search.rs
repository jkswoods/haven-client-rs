//! Server search stays in one room by default. Cross-channel matches are
//! read-only links rather than rows with the current room's menu actions.
use super::*;
use crate::chat::public_channel;
const PAGE: i64 = 25;
const SETTLE: Duration = Duration::from_millis(430);

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Order {
    #[default]
    Newest,
    Oldest,
    Relevant,
}
impl Order {
    fn wire(self) -> &'static str {
        match self {
            Self::Newest => "newest",
            Self::Oldest => "oldest",
            Self::Relevant => "relevant",
        }
    }
}
#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Pick {
    #[default]
    Main,
    Channel,
    Person,
    Tag,
    Before,
    After,
    During,
}
impl Pick {
    fn token(self) -> &'static str {
        match self {
            Self::Channel => "in",
            Self::Person => "from",
            Self::Tag => "tag",
            Self::Before => "before",
            Self::After => "after",
            Self::During => "during",
            Self::Main => "",
        }
    }
    fn build(self, term: &str) -> Option<String> {
        let term = term.trim();
        if term.is_empty() || term.len() > 100 || term.contains(['"', '\n', '\r']) {
            return None;
        }
        match self {
            Self::Tag => Some(format!("tag:\"{term}\"")),
            Self::Before | Self::After | Self::During => {
                let date = time::Date::parse(
                    term,
                    time::macros::format_description!("[year]-[month]-[day]"),
                )
                .ok()?;
                Some(format!("{}:{date}", self.token()))
            }
            Self::Person
                if !term.trim_start_matches('@').is_empty()
                    && !term.contains(char::is_whitespace) =>
            {
                Some(format!("from:{}", term.trim_start_matches('@')))
            }
            _ => None,
        }
    }
}
#[derive(Default)]
pub(crate) struct Search {
    all: bool,
    order: Order,
    page: u32,
    menu: Pick,
    term: String,
    waiting: Option<(Instant, u32)>,
    wide: bool,
    query: String,
}
// Haven removes quoted tags before it parses channel filters. Keep a
// multi-word tag intact, including a word that looks like another filter.
fn terms(mut query: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        query = query.trim_start();
        let first = query.split_whitespace().next()?;
        let len = if first
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("tag:\""))
        {
            query[5..].find('"').map_or(first.len(), |end| end + 6)
        } else {
            first.len()
        };
        let (term, rest) = query.split_at(len);
        query = rest;
        Some(term)
    })
}
fn scope(query: &str) -> Option<&str> {
    terms(query)
        .filter_map(|term| {
            let (k, v) = term.split_once(':')?;
            (k.eq_ignore_ascii_case("in") && !v.is_empty()).then_some(v)
        })
        .last()
}
fn replace(text: &mut String, token: &str) {
    let Some((key, value)) = token.split_once(':') else {
        return;
    };
    let mut words = terms(text)
        .filter(|part| {
            !part
                .split_once(':')
                .is_some_and(|(k, _)| k.eq_ignore_ascii_case(key))
        })
        .collect::<Vec<_>>();
    if !value.is_empty() {
        words.push(token);
    }
    *text = words.join(" ");
}
impl App {
    fn remote_search(&self) -> bool {
        !self.prefs.streamer
            && self.retry.is_none()
            && self.active["code"].is_string()
            && !["is_dm", "is_group", "encrypted", "e2e_enabled"]
                .iter()
                .any(|k| flag(&self.active, k))
            && (!flag(&self.active, "is_nsfw") || self.nav.nsfw)
    }
    pub(crate) fn clear_search(&mut self) {
        self.filter.clear();
        self.nav.input_time = None;
        self.nav.lookup = None;
        self.nav.search_ui = Search::default();
        self.nav.lookup_token = self.nav.lookup_token.wrapping_add(1);
        self.nav.find = false;
        self.feed.changed();
    }
    fn search_changed(&mut self) {
        self.nav.lookup = None;
        self.nav.lookup_token = self.nav.lookup_token.wrapping_add(1);
        self.nav.search_ui.page = 1;
        self.nav.search_ui.waiting = None;
        self.nav.search_ui.query.clear();
        self.nav.input_time =
            (!self.filter.trim().is_empty() && self.remote_search()).then(Instant::now);
        self.feed.changed();
    }
    pub(crate) fn search_now(&mut self, page: u32) {
        self.nav.input_time = None;
        if !self.remote_search() || self.filter.trim().is_empty() {
            return;
        }
        let state = &mut self.nav.search_ui;
        let term = self.filter.trim();
        state.wide = state.all || scope(term).is_some();
        let query = if state.wide {
            term.to_owned()
        } else {
            format!("{term} in:#{}", s(&self.active, "code"))
        };
        if query.encode_utf16().count() > 300 {
            self.status = "Shorten the search to fit Haven’s 300 character limit.".into();
            return;
        }
        state.query = query.clone();
        // Keep the displayed page stable until Haven accepts the request.
        let page = page.clamp(1, 10000);
        state.waiting = Some((Instant::now(), page));
        self.nav.lookup_token = self.nav.lookup_token.wrapping_add(1);
        let body = json!({"query":query,"token":self.nav.lookup_token,"sort":state.order.wire(),"page":page});
        self.emit("search-messages", body);
    }
    pub(crate) fn search_reply(&mut self, event: &str, data: &Value) {
        if !self.remote_search()
            || self.filter.is_empty()
            || data["token"] != self.nav.lookup_token
            || self.nav.search_ui.waiting.is_none()
        {
            return;
        }
        let state = &mut self.nav.search_ui;
        if event == "search-throttled" {
            state.waiting = None;
            self.status = "Please wait a moment before searching again.".into();
            return;
        }
        if data["query"].as_str().is_some_and(|q| q != state.query) {
            return;
        }
        let Some((_, page)) = state.waiting.take() else {
            return;
        };
        state.page = page;
        let cross = state.wide;
        self.nav.lookup = Some(
            data["results"]
                .as_array()
                .into_iter()
                .flatten()
                .take(PAGE as usize)
                .filter(|m| {
                    if m["channel_code"] == self.active["code"] {
                        return true;
                    }
                    cross
                        && crate::inbox::valid(m)
                        && self.channels.iter().any(|ch| {
                            ch["code"] == m["channel_code"] && public_channel(ch, &self.channels)
                        })
                })
                .cloned()
                .map(|mut m| {
                    dm::incoming(&mut m, false);
                    let code = s(&m, "channel_code").to_owned();
                    crate::messages::sensitivity::check_excerpt(
                        &self.active,
                        &self.messages,
                        &code,
                        &mut m,
                    );
                    m
                })
                .collect(),
        );
        self.nav.total = data["total"].as_i64().unwrap_or(0).max(0);
        self.feed.changed();
    }
    fn filter_menu(&mut self, ui: &mut eg::Ui, p: Palette) {
        let mut token = None;
        let mut clear_channel = false;
        let state = &mut self.nav.search_ui;
        let sort = state.order;
        let all = state.all;
        ui.set_width(276_f32.min(ui.ctx().content_rect().width() - 40.));
        let height = (ui.ctx().content_rect().height() - 140.).clamp(120., 352.);
        eg::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if state.menu == Pick::Main {
                    ui.label(bold("Search in", 13.).color(p.secondary));
                    let selected = scope(&self.filter);
                    ui.horizontal_wrapped(|ui| {
                        for (label, everywhere) in [("This channel", false), ("All channels", true)]
                        {
                            if w::hand(ui.selectable_label(
                                selected.is_none() && state.all == everywhere,
                                label,
                            ))
                            .clicked()
                            {
                                state.all = everywhere;
                                clear_channel = selected.is_some();
                            }
                        }
                        let label = selected
                            .map(|term| {
                                let room = if let Some(code) = term.strip_prefix('#') {
                                    self.channels
                                        .iter()
                                        .find(|c| {
                                            c["code"] == code && public_channel(c, &self.channels)
                                        })
                                        .map_or("Channel", |c| s(c, "name"))
                                } else {
                                    term
                                };
                                format!("#{}", preview(room, 28))
                            })
                            .unwrap_or_else(|| "Choose channel…".into());
                        if w::hand(ui.selectable_label(selected.is_some(), label)).clicked() {
                            state.menu = Pick::Channel;
                            state.term.clear();
                        }
                    });
                    ui.label(bold("Sort by", 13.).color(p.secondary));
                    ui.horizontal_wrapped(|ui| {
                        for (order, label) in [
                            (Order::Newest, "Newest"),
                            (Order::Oldest, "Oldest"),
                            (Order::Relevant, "Relevance"),
                        ] {
                            w::hand(ui.selectable_value(&mut state.order, order, label));
                        }
                    });
                    ui.separator();
                    ui.label(bold("Add a filter", 13.).color(p.secondary));
                    ui.horizontal_wrapped(|ui| {
                        for (kind, label) in [
                            (Pick::Person, "Author"),
                            (Pick::Tag, "Tag"),
                            (Pick::During, "On date"),
                            (Pick::Before, "Before"),
                            (Pick::After, "After"),
                        ] {
                            if w::hand(ui.button(label)).clicked() {
                                state.menu = kind;
                                state.term.clear();
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (label, t) in [
                            ("Pinned", "pinned:true"),
                            ("Mentions me", "mentions:me"),
                            ("Image", "has:image"),
                            ("Video", "has:video"),
                            ("Audio", "has:audio"),
                            ("File", "has:file"),
                            ("Link", "has:link"),
                        ] {
                            if w::hand(ui.button(label)).clicked() {
                                token = Some(t.to_owned());
                            }
                        }
                    });
                } else {
                    if w::hand(ui.link("‹ All filters")).clicked() {
                        state.menu = Pick::Main;
                        return;
                    }
                    let placeholder = match state.menu {
                        Pick::Person => "Username",
                        Pick::Channel => "Channel name",
                        Pick::Tag => "Tag name",
                        _ => "YYYY-MM-DD",
                    };
                    let field = ui.edit(
                        eg::TextEdit::singleline(&mut state.term)
                            .hint_text(placeholder)
                            .char_limit(96)
                            .desired_width(ui.available_width() - 14.),
                    );
                    let apply = field.lost_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter));
                    if state.menu != Pick::Channel {
                        let value = state.menu.build(&state.term);
                        if w::hand(ui.add_enabled(value.is_some(), eg::Button::new("Add filter")))
                            .clicked()
                            || apply
                        {
                            token = value;
                        }
                    }
                    let needle = state.term.to_lowercase();
                    if state.menu == Pick::Channel {
                        for ch in self
                            .channels
                            .iter()
                            .filter(|v| {
                                !flag(v, "is_category")
                                    && public_channel(v, &self.channels)
                                    && s(v, "name").to_lowercase().contains(&needle)
                            })
                            .take(50)
                        {
                            if w::hand(ui.selectable_label(false, title(ch))).clicked() {
                                token = Some(format!("in:#{}", s(ch, "code")));
                            }
                        }
                    }
                    if state.menu == Pick::Person {
                        let mut seen = std::collections::BTreeSet::new();
                        let mut shown = 0;
                        for u in self.nav.mentions.iter().chain(&self.people) {
                            let name = s(u, "username");
                            let login = u["loginName"].as_str().unwrap_or(name);
                            if login.is_empty()
                                || !seen.insert(login)
                                || !(name.to_lowercase().contains(&needle)
                                    || login.to_lowercase().contains(&needle))
                            {
                                continue;
                            }
                            if w::hand(ui.selectable_label(false, format!("{name}  @{login}")))
                                .clicked()
                            {
                                token = Pick::Person.build(login);
                            }
                            shown += 1;
                            if shown == 50 {
                                break;
                            }
                        }
                    }
                }
            });
        let changed = clear_channel || all != state.all || sort != state.order || token.is_some();
        if clear_channel {
            replace(&mut self.filter, "in:");
        }
        if let Some(token) = token {
            replace(&mut self.filter, &token);
            state.menu = Pick::Main;
            state.term.clear();
            ui.close();
        }
        if changed {
            self.search_changed();
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn find_messages(&mut self, ui: &mut eg::Ui, width: f32, focus: bool) {
        let p = self.colors();
        let remote = self.remote_search();
        if remote {
            let filter = w::tool_at(
                ui,
                p,
                i::SLIDERS_HORIZONTAL,
                "Search filters and sort",
                scope(&self.filter).is_some()
                    || self.nav.search_ui.all
                    || self.nav.search_ui.order != Order::Newest,
                27.,
                15.,
                p.secondary,
            );
            eg::Popup::menu(&filter)
                .close_behavior(eg::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| self.filter_menu(ui, p));
        }
        let find = ui.edit(
            eg::TextEdit::singleline(&mut self.filter)
                .id_salt(("find", self.session_id))
                .desired_width((width - if remote { 46. } else { 14. }).max(28.))
                .hint_text(if self.nav.search_ui.all && remote {
                    "All channels"
                } else if remote {
                    "Search"
                } else {
                    "Find here"
                })
                .margin(eg::Margin::symmetric(7, 6)),
        );
        if std::mem::take(&mut self.nav.focus_find) || focus {
            find.request_focus()
        }
        if find.changed() {
            self.search_changed();
        }
        if (find.lost_focus() || find.has_focus()) && ui.input(|i| i.key_pressed(eg::Key::Escape)) {
            self.clear_search();
            return;
        }
        if find.lost_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter)) {
            self.search_now(1);
        }
        if let Some(t) = self.nav.input_time {
            if t.elapsed() >= SETTLE {
                self.search_now(1);
            } else {
                ui.ctx()
                    .request_repaint_after(SETTLE.saturating_sub(t.elapsed()))
            }
        }
        if let Some((t, _)) = self.nav.search_ui.waiting {
            let wait = Duration::from_secs(12).saturating_sub(t.elapsed());
            if wait.is_zero() {
                self.nav.search_ui.waiting = None;
                self.status = "Search timed out. Press Enter to retry.".into();
            } else {
                ui.ctx().request_repaint_after(wait)
            }
        }
    }

    pub(crate) fn search_header(&mut self, ui: &mut eg::Ui, p: Palette) -> bool {
        let mut next = None;
        let page = self.nav.search_ui.page.max(1);
        let total = self.nav.total;
        let waiting = self.nav.search_ui.waiting.is_some();
        ui.horizontal_wrapped(|ui| {
            let count = if waiting {
                "Searching…".to_owned()
            } else if self.nav.lookup.is_some() {
                let pages = ((total - 1) / PAGE + 1).max(1);
                if total > PAGE {
                    format!("{total} results · {page}/{pages}")
                } else {
                    format!("{total} results")
                }
            } else {
                "Filtering loaded messages".into()
            };
            ui.colored_label(p.muted, count);
            if self.nav.lookup.is_some() && (page > 1 || total > PAGE) {
                if w::hand(ui.add_enabled(!waiting && page > 1, eg::Button::new("Previous")))
                    .clicked()
                {
                    next = Some(page - 1);
                }
                if w::hand(ui.add_enabled(
                    !waiting && i64::from(page) * PAGE < total && page < 10000,
                    eg::Button::new("Next"),
                ))
                .clicked()
                {
                    next = Some(page + 1);
                }
            }
            if w::hand(ui.button("Clear search")).clicked() {
                self.clear_search();
            }
        });
        if let Some(next) = next {
            self.search_now(next);
        }
        if !self.nav.search_ui.wide || self.filter.is_empty() {
            return false;
        }
        let Some(rows) = self.nav.lookup.as_ref() else {
            return true;
        };
        let mut jump = None;
        eg::ScrollArea::vertical()
            .id_salt(("channel-results", self.nav.lookup_token))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut shown = 0;
                for m in rows {
                    let Some(ch) = self.channels.iter().find(|ch| {
                        ch["code"] == m["channel_code"] && public_channel(ch, &self.channels)
                    }) else {
                        continue;
                    };
                    let Some(id) = m["id"].as_i64().filter(|_| crate::inbox::valid(m)) else {
                        continue;
                    };
                    let unchecked = flag(m, "_unchecked_preview");
                    let text = crate::messages::sensitivity::summary(m);
                    let summary = if unchecked {
                        "Open the original message"
                    } else {
                        &text
                    };
                    let label = format!(
                        "{}   ·   {}   ·   {}\n{}",
                        preview(&title(ch), 42),
                        preview(s(m, "username"), 32),
                        preview(s(m, "created_at"), 10),
                        summary
                    );
                    ui.push_id(id, |ui| {
                        let label = eg::Label::new(label)
                            .wrap()
                            .selectable(false)
                            .halign(eg::Align::LEFT)
                            .sense(eg::Sense::click());
                        if w::hand(ui.add_sized([ui.available_width(), 48.], label))
                            .on_hover_text("Go to message")
                            .clicked()
                        {
                            jump = Some((ch.clone(), id));
                        }
                        if unchecked && !self.prefs.streamer {
                            crate::messages::sensitivity::peek(ui, &text);
                        }
                    });
                    ui.separator();
                    shown += 1;
                }
                if shown == 0 {
                    ui.label("No public results on this page.");
                }
            });
        if let Some((room, id)) = jump {
            self.select_around(room, Some(id));
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_replaces_one_criterion_and_validates_dates() {
        let mut text = "map tag:\"blue sky\" pinned:true".to_string();
        replace(&mut text, "has:video");
        replace(&mut text, "tag:\"new tag\"");
        assert_eq!(text, "map pinned:true has:video tag:\"new tag\"");
        assert!(Pick::Person.build("@").is_none());
        assert_eq!(scope(r#"tag:"road  IN:town" from:tom"#), None);
        assert_eq!(scope(r#"tag:"road IN:town" IN:#studio"#), Some("#studio"));
        assert_eq!(Pick::After.build("2026-02-29"), None);
        assert_eq!(
            Pick::During.build("2028-02-29").as_deref(),
            Some("during:2028-02-29")
        );
    }
    #[test]
    fn channel_menu_switches_back_to_this_room_without_destroying_a_quoted_tag() {
        use crate::widgets::dialog::harness::Dialog;
        for size in [eg::vec2(520., 480.), eg::vec2(1180., 720.)] {
            let ch = json!({"id":1,"code":"home","name":"general"});
            let (tx, mut rx) = crate::protocol::commands();
            let phrase = r#"map tag:"road in:town""#;
            let app = App {
                active: ch.clone(),
                channels: vec![
                    ch,
                    json!({"id":2,"code":"other","name":"studio"}),
                    json!({"id":3,"code":"hidden","name":"private","is_private":true}),
                ],
                filter: phrase.into(),
                tx: Some(tx),
                ..Default::default()
            };
            let mut d = Dialog::new(app, size, |app, ctx, _| {
                eg::Area::new("search".into())
                    .fixed_pos(eg::pos2(20., 20.))
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| app.find_messages(ui, 268., false));
                    });
            });
            d.item.search_now(1);
            let (_, req) = crate::protocol::drain(&mut rx).next().unwrap();
            assert_eq!(req["query"], format!("{phrase} in:#home"));
            let menu = i::SLIDERS_HORIZONTAL.to_string();
            d.click(&menu);
            d.click("Choose channel…");
            assert!(!d.visible("#private"));
            d.click("#studio");
            assert_eq!(scope(&d.item.filter), Some("#other"));
            d.click(&menu);
            assert!(d.visible("#studio"));
            d.click("This channel");
            assert_eq!(d.item.filter, phrase);
            assert!(!d.item.nav.search_ui.all);
            d.click("All channels");
            assert!(d.item.nav.search_ui.all);
        }
    }

    #[test]
    fn a_throttled_next_page_keeps_the_number_and_visible_results_in_sync() {
        let (tx, mut rx) = crate::protocol::commands();
        let mut app = App {
            active: json!({"code":"home"}),
            filter: "test".into(),
            tx: Some(tx),
            ..Default::default()
        };
        app.search_now(2);
        let (_, req) = crate::protocol::drain(&mut rx).next().unwrap();
        app.search_reply(
            "search-results",
            &json!({"token":req["token"],"total":62,"results":[{"id":9,"channel_code":"home"}]}),
        );
        assert_eq!(app.nav.search_ui.page, 2);
        app.search_now(3);
        let (_, req) = crate::protocol::drain(&mut rx).next().unwrap();
        assert_eq!(req["page"], 3);
        app.search_reply("search-throttled", &json!({"token":req["token"]}));
        assert_eq!(app.nav.search_ui.page, 2);
        assert_eq!(app.nav.lookup.as_ref().unwrap()[0]["id"], 9);
        assert!(app.nav.search_ui.waiting.is_none());
    }
    #[test]
    fn scope_page_and_sort_are_explicit_and_late_replies_cannot_cross_rooms() {
        let (tx, mut rx) = crate::protocol::commands();
        let ch = json!({"id":1,"code":"one","name":"One"});
        let mut app = App {
            active: ch.clone(),
            channels: vec![
                ch,
                json!({"code":"two","id":2}),
                json!({"code":"dm","id":3,"is_dm":true}),
            ],
            filter: "has:video".into(),
            tx: Some(tx),
            ..Default::default()
        };
        app.search_changed();
        app.search_now(1);
        let first = crate::protocol::drain(&mut rx).next().unwrap();
        assert_eq!(first.1["query"], "has:video in:#one");
        app.nav.search_ui.all = true;
        app.nav.search_ui.order = Order::Oldest;
        app.search_now(2);
        let chosen = crate::protocol::drain(&mut rx).next().unwrap();
        assert_eq!(chosen.1["query"], "has:video");
        assert_eq!(chosen.1["page"], 2);
        assert_eq!(chosen.1["sort"], "oldest");
        app.search_reply("search-results", &first.1);
        assert!(app.nav.lookup.is_none());
        app.search_reply("search-results",&json!({"token":chosen.1["token"],"total":30,"results":[{"id":9,"channel_code":"two"},{"id":7,"channel_code":"dm"},{"id":8,"channel_code":"revoked"}]}));
        assert_eq!(app.nav.lookup.as_ref().unwrap().len(), 1);
        app.clear_search();
        app.filter = "B".into();
        app.active = app.channels[2].clone();
        app.search_now(1);
        assert!(crate::protocol::drain(&mut rx).next().is_none());
    }

    #[test]
    #[ignore = "requires the two-page search history in dev.py fixture chat"]
    fn search_and_links_round_trip() {
        use crate::loopback::{feature_room, until};
        assert_eq!(
            std::env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(),
            Ok("1")
        );
        let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
        let ctx = eg::Context::default();
        let search = |a: &mut App, query: &str, all: bool, order: Order, page: u32| {
            a.filter = query.into();
            a.search_changed();
            a.nav.search_ui.all = all;
            a.nav.search_ui.order = order;
            a.search_now(page);
            until(a, "search page", |a| a.nav.lookup.is_some());
            a.nav.lookup.clone().unwrap()
        };
        let first = search(&mut app, "Waypoint from:birch", false, Order::Oldest, 1);
        assert_eq!(app.nav.total, 28);
        assert_eq!(first.len(), 25);
        assert_eq!(first[0]["content"], "Waypoint marker 00");
        let last = search(&mut app, "Waypoint from:birch", false, Order::Oldest, 2);
        assert_eq!(last.len(), 3);
        assert_eq!(last[2]["content"], "Waypoint marker 27");
        let date = &s(&last[0], "created_at")[..10];
        let dated = search(
            &mut app,
            &format!("Waypoint during:{date}"),
            true,
            Order::Newest,
            1,
        );
        assert_eq!(dated.len(), 25);
        assert_eq!(dated[0]["content"], "Waypoint marker 27");
        let rows = search(&mut app, "Waypoint in:tactics", false, Order::Relevant, 1);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|m| flag(m, "_unchecked_preview")));
        let reply = rows
            .iter()
            .find(|m| m["content"] == "Waypoint reply")
            .unwrap();
        let parent = rows
            .iter()
            .find(|m| m["content"] == "Waypoint rendezvous")
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let other = app
            .channels
            .iter()
            .find(|c| c["name"] == "tactics")
            .unwrap();
        let link = app.share_link(other, reply["id"].as_i64()).unwrap();
        ctx.open_url(eg::OpenUrl::new_tab(link));
        app.follow_haven_links(&ctx);
        until(&mut app, "link to a reply opens its thread", |a| {
            a.active["name"] == "tactics"
                && a.current_thread() == Some(parent)
                && a.discussion_message(reply["id"].as_i64().unwrap())
                    .is_some_and(|m| m["content"] == "Waypoint reply")
        });
        assert!(app.filter.is_empty());
        let m = app
            .messages
            .iter()
            .find(|m| m["id"] == parent)
            .unwrap()
            .clone();
        app.draft = "Joining you".into();
        app.action(&ctx, m, crate::messages::Action::Quote);
        assert!(
            app.draft.starts_with("Joining you\n") && app.draft.contains("> Waypoint rendezvous")
        );
        app.submit();
        until(&mut app, "quote saved on original channel", |a| {
            a.messages
                .iter()
                .any(|m| m["quoteOf"] == parent && m["user_id"] == a.identity["id"])
        });
    }
}

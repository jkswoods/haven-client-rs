//! Haven command discovery. Public commands run on Haven. DM text transforms
//! run before encryption, without sending arguments to a bot or service.
use super::*;
use crate::{chat::preview, flag, people::display, protocol, theme::bold, Value};
use std::sync::mpsc::{self, Receiver};

const BUILTINS: &[(&str, &str, &str)] = &[
    ("me", "action", "Write an action in your name"),
    ("spoiler", "text", "Hide text until it’s revealed"),
    ("shrug", "[text]", "Add a shrug"),
    ("roll", "[2d6]", "Roll dice"),
    ("flip", "", "Flip a coin"),
    (
        "time",
        "[time]",
        "Insert a timestamp in each reader’s time zone",
    ),
    ("gif", "[search]", "Choose a GIF"),
    ("poll", "[question]", "Make a poll"),
    ("schedule", "[text]", "Send a message later"),
    ("play", "song or URL", "Queue music in your current call"),
    ("nick", "name", "Change your display name"),
    ("clear", "", "Clear this view locally"),
    ("break", "message", "Start a separate message group"),
    ("tts", "text", "Send a text-to-speech message"),
    ("tts:stop", "", "Stop speech on this device"),
    ("afk", "", "Say you’re away from the keyboard"),
    ("brb", "", "Say you’ll be right back"),
    ("bbs", "", "Say you’ll be back soon"),
    ("hug", "@name", "Give someone a hug"),
    ("wave", "[text]", "Wave hello"),
    ("tableflip", "[text]", "Flip a table"),
    ("unflip", "[text]", "Put the table back"),
    ("lenny", "[text]", "Add a Lenny face"),
    ("disapprove", "[text]", "Add a look of disapproval"),
    ("boobs", "", "Add a text emoticon"),
    ("butt", "", "Add a text emoticon"),
];
#[derive(Debug, Clone)]
struct Bot {
    channel: String,
    cmd: String,
    detail: String,
}
fn bots(data: &Value) -> Vec<Bot> {
    let mut seen = std::collections::BTreeSet::new();
    data["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .take(2048)
        .filter_map(|row| {
            let cmd = s(row, "command").trim().to_ascii_lowercase();
            let channel = s(row, "channel_code");
            // The discovery endpoint flattens subcommands to "base sub".
            // Haven's slash parser accepts letters only for the first word.
            let (base, sub) = cmd
                .split_once(' ')
                .map_or((cmd.as_str(), None), |(a, b)| (a, Some(b)));
            if base.is_empty()
                || base.len() > 32
                || !base.bytes().all(|b| b.is_ascii_alphabetic())
                || sub.is_some_and(|v| {
                    v.is_empty() || v.len() > 32 || !v.bytes().all(|b| b.is_ascii_alphanumeric())
                })
                || channel.is_empty()
                || channel.len() > 80
                || BUILTINS.iter().any(|v| v.0 == base)
                || !seen.insert((channel, cmd.clone()))
            {
                return None;
            }
            let desc = preview(s(row, "description"), 90);
            let name = preview(s(row, "bot_name"), 25);
            Some(Bot {
                cmd,
                channel: channel.into(),
                detail: format!("{name}  ·  {desc}"),
            })
        })
        .collect()
}
#[derive(Default)]
pub(super) struct Catalog {
    list: Vec<Bot>,
    request: Option<Receiver<Result<Vec<Bot>, String>>>,
    at: Option<Instant>,
    failed: bool,
}
#[derive(Default)]
pub(super) struct Suggest {
    prefix: String,
    index: usize,
    hidden: bool,
    pub(super) selecting: bool,
}
#[derive(Clone)]
struct Choice {
    cmd: String,
    usage: String,
    desc: String,
    bot: bool,
}
impl App {
    fn load_commands(&mut self, ctx: &eg::Context) {
        if flag(&self.active, "is_dm") || !self.connected || self.retry.is_some() {
            return;
        }
        let cat = &mut self.options.commands;
        if let Some(rx) = &cat.request {
            match rx.try_recv() {
                Ok(Ok(rows)) => {
                    cat.list = rows;
                    cat.failed = false;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                _ => {
                    cat.list.clear();
                    cat.failed = true;
                }
            }
            cat.request = None;
            cat.at = Some(Instant::now());
        }
        if cat
            .at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(if cat.failed { 15 } else { 120 }))
        {
            return;
        }
        let (host, token, ctx) = (self.host.clone(), self.token.clone(), ctx.clone());
        let (tx, rx) = mpsc::channel();
        cat.request = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(
                protocol::get_json(&host, "/api/bot-commands", Some(&token))
                    .map(|rows| bots(&rows)),
            );
            ctx.request_repaint();
        });
    }
    fn choices(&self, query: &str, full: bool) -> Vec<Choice> {
        let q = query.trim_start_matches('/').to_lowercase();
        let dm = flag(&self.active, "is_dm");
        let mut choices = Vec::new();
        for &(cmd, args, desc) in BUILTINS {
            if !cmd.starts_with(&q) && !(full && desc.to_lowercase().contains(&q)) {
                continue;
            }
            if dm
                && matches!(
                    cmd,
                    "tts" | "tts:stop" | "break" | "poll" | "schedule" | "play"
                )
                || cmd == "tts" && !self.channel_permission("use_tts")
                || cmd == "play" && !self.music_allowed()
            {
                continue;
            }
            choices.push(Choice {
                cmd: cmd.into(),
                usage: args.into(),
                desc: desc.into(),
                bot: false,
            });
        }
        if !dm {
            for bot in &self.options.commands.list {
                if bot.channel == self.active["code"]
                    && (bot.cmd.starts_with(&q) || full && bot.detail.to_lowercase().contains(&q))
                {
                    choices.push(Choice {
                        cmd: bot.cmd.clone(),
                        usage: String::new(),
                        desc: bot.detail.clone(),
                        bot: true,
                    });
                }
            }
        }
        choices.sort_by_key(|v| u8::from(v.cmd != q));
        choices
    }
    fn use_command(&mut self, ctx: &eg::Context, item: &Choice) {
        let id = self.composer_id();
        let replace = if self
            .draft
            .strip_prefix('/')
            .is_some_and(|prefix| item.cmd.starts_with(&prefix.to_ascii_lowercase()))
        {
            0..self.draft.chars().count()
        } else if self.draft.starts_with('/') {
            0..self
                .draft
                .chars()
                .take_while(|c| !c.is_whitespace())
                .count()
        } else {
            0..0
        };
        let tail = if self
            .draft
            .chars()
            .nth(replace.end)
            .is_some_and(char::is_whitespace)
        {
            ""
        } else {
            " "
        };
        insert(
            ctx,
            id,
            &mut self.draft,
            replace,
            &format!("/{}{tail}", item.cmd),
        );
        self.options.slash = Default::default();
        self.nav.composer_focus = true;
    }
    pub(super) fn command_list(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        filter: &mut String,
        height: f32,
    ) -> bool {
        self.load_commands(ui.ctx());
        ui.edit(
            eg::TextEdit::singleline(filter)
                .hint_text("Find a command")
                .desired_width(f32::INFINITY)
                .margin(8)
                .char_limit(64),
        );
        let items = self.choices(filter, true);
        let mut chosen = None;
        eg::ScrollArea::vertical()
            .max_height((height - 54.).max(110.))
            .id_salt("command-list")
            .show(ui, |ui| {
                for (n, c) in items.iter().enumerate() {
                    if command_row(ui, p, c, false).clicked() {
                        chosen = Some(n);
                    }
                }
                if self.options.commands.request.is_some() {
                    ui.spinner();
                }
                if items.is_empty() {
                    ui.label("No matching commands.");
                }
                if self.options.commands.failed && !flag(&self.active, "is_dm") {
                    ui.colored_label(p.secondary, "Couldn’t load this channel’s bot commands.");
                }
            });
        if let Some(n) = chosen {
            self.use_command(ui.ctx(), &items[n]);
            return true;
        }
        false
    }
    pub(super) fn complete_slash(&mut self, ui: &mut eg::Ui, id: eg::Id, p: Palette) -> bool {
        if !self.draft.starts_with('/')
            || self.draft.len() > 66
            || self
                .draft
                .split_once(' ')
                .is_some_and(|(_, sub)| sub.chars().any(char::is_whitespace))
            || self.files.pending.is_some()
        {
            self.options.slash = Default::default();
            return false;
        }
        self.load_commands(ui.ctx());
        let choices = self.choices(&self.draft, false);
        if choices.is_empty() {
            self.options.slash = Default::default();
            return false;
        }
        let Some(anchor) = self.options.anchor else {
            return false;
        };
        let state = &mut self.options.slash;
        if state.prefix != self.draft {
            *state = Suggest {
                prefix: self.draft.clone(),
                ..Default::default()
            };
        }
        if state.hidden {
            return false;
        }
        let key = |key| ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, key));
        if key(eg::Key::Escape) {
            state.hidden = true;
            return true;
        }
        let count = choices.len().min(128);
        state.index = state.index.min(count - 1);
        let mut moved = false;
        if key(eg::Key::ArrowDown) {
            state.index = (state.index + 1) % count;
            moved = true;
        }
        if key(eg::Key::ArrowUp) {
            state.index = (state.index + count - 1) % count;
            moved = true;
        }
        let current = &choices[state.index];
        let exact = current.cmd.eq_ignore_ascii_case(&self.draft[1..]);
        let mut select = key(eg::Key::Tab) || (!exact && key(eg::Key::Enter));
        let width = ui.available_width().clamp(178., 502.);
        let rows = ((anchor.top() - 40.) / 46.).floor().clamp(2., 6.);
        let height = 46. * rows - 2.;
        let area = eg::Area::new(id.with("commands"))
            .order(eg::Order::Foreground)
            .fixed_pos(anchor.left_top() - eg::vec2(3., 14.))
            .pivot(eg::Align2::LEFT_BOTTOM)
            .show(ui.ctx(), |ui| {
                eg::Frame::new()
                    .fill(p.card)
                    .stroke(w::stroke(p))
                    .inner_margin(7)
                    .corner_radius(11)
                    .show(ui, |ui| {
                        ui.set_width(width - 14.);
                        ui.spacing_mut().item_spacing.y = 2.;
                        ui.spacing_mut().scroll = eg::style::ScrollStyle::thin();
                        eg::ScrollArea::vertical()
                            .id_salt(("complete", &state.prefix))
                            .max_height(height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for (index, c) in choices.iter().enumerate().take(128) {
                                    let r = command_row(ui, p, c, index == state.index);
                                    if index == state.index && moved {
                                        r.scroll_to_me(None);
                                    }
                                    if r.clicked() {
                                        state.index = index;
                                        select = true;
                                    }
                                }
                            });
                    });
            });
        state.selecting = ui.input(|s| {
            s.pointer.primary_down()
                && s.pointer
                    .interact_pos()
                    .is_some_and(|at| area.response.rect.contains(at))
        });
        if select {
            let index = state.index;
            self.use_command(ui.ctx(), &choices[index]);
        }
        true
    }
}
fn command_row(ui: &mut eg::Ui, p: Palette, c: &Choice, selected: bool) -> eg::Response {
    let (r, response) =
        ui.allocate_exact_size(eg::vec2(ui.available_width() - 8., 44.), eg::Sense::click());
    response.widget_info(|| {
        eg::WidgetInfo::labeled(
            eg::WidgetType::Button,
            response.enabled(),
            format!("/{}", c.cmd),
        )
    });
    if selected || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 7, p.active);
    }
    w::icon(
        ui.painter(),
        r.left_center() + eg::vec2(17., 0.),
        if c.bot { i::BOT } else { i::SLASH },
        17.,
        p.accent,
    );
    let at = ui.painter_at(r);
    let pos = r.min + eg::vec2(36., 3.);
    let first = at.text(
        pos,
        eg::Align2::LEFT_TOP,
        format!("/{}", c.cmd),
        eg::FontId::proportional(14.),
        p.text,
    );
    at.text(
        first.right_top() + eg::vec2(8., 0.),
        eg::Align2::LEFT_TOP,
        &c.usage,
        eg::FontId::proportional(13.),
        p.muted,
    );
    at.text(
        pos + eg::vec2(0., 19.),
        eg::Align2::LEFT_TOP,
        &c.desc,
        eg::FontId::proportional(12.),
        p.secondary,
    );
    w::hand(response).on_hover_text(&c.desc)
}
fn parse(text: &str) -> Option<(String, &str)> {
    let tail = text.trim().strip_prefix('/')?;
    let split = tail.find(char::is_whitespace).unwrap_or(tail.len());
    let cmd = tail[..split].to_ascii_lowercase();
    (!cmd.is_empty() && (cmd == "tts:stop" || cmd.bytes().all(|b| b.is_ascii_alphabetic())))
        .then(|| (cmd, tail[split..].trim()))
}
fn roll(sides: u32) -> u32 {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0; 4];
    let _ = SystemRandom::new().fill(&mut bytes);
    1 + u32::from_le_bytes(bytes) % sides.max(1)
}
fn dm_transform(cmd: &str, arg: &str, name: &str) -> Option<String> {
    let suffix = |text: &str| {
        if arg.is_empty() {
            text.to_owned()
        } else {
            format!("{arg} {text}")
        }
    };
    Some(match cmd {
        "me" => format!("_{name} {arg}_"),
        "spoiler" => format!("||{arg}||"),
        "shrug" => suffix("¯\\_(ツ)_/¯"),
        "tableflip" => suffix("(╯°□°)╯︵ ┻━┻"),
        "unflip" => suffix("┬─┬ ノ( ゜-゜ノ)"),
        "lenny" => suffix("( ͡° ͜ʖ ͡°)"),
        "disapprove" => suffix("ಠ_ಠ"),
        "boobs" => "( . Y . )".into(),
        "butt" => "( . )( . )".into(),
        "bbs" => format!("🕐 {name} will be back soon"),
        "brb" => format!("⏳ {name} will be right back"),
        "afk" => format!("💤 {name} is away from keyboard"),
        "hug" => format!("🤗 {name} hugs {arg}"),
        "wave" => format!("👋 {name} waves {arg}").trim_end().into(),
        "flip" => format!(
            "🪙 {name} flipped a coin. **{}**!",
            if roll(2) == 1 { "Heads" } else { "Tails" }
        ),
        "roll" => {
            let parts = arg.split_once(['d', 'D']);
            let qty = parts
                .and_then(|v| v.0.parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, 20);
            let sides = parts
                .and_then(|v| v.1.parse::<u32>().ok())
                .unwrap_or(6)
                .clamp(1, 1000);
            let rolls = (0..qty).map(|_| roll(sides)).collect::<Vec<_>>();
            format!(
                "🎲 {name} rolled {qty}d{sides} {rolls:?} = **{}**",
                rolls.iter().sum::<u32>()
            )
        }
        _ => return None,
    })
}

pub(super) struct Search {
    code: String,
    start: Instant,
    query: String,
    waiting: Instant,
    results: Option<Vec<(String, String)>>,
}
impl Search {
    pub(super) fn receive(&mut self, data: &Value) {
        if data["query"] != self.query {
            return;
        }
        self.results = Some(
            data["results"]
                .as_array()
                .into_iter()
                .flatten()
                .take(10)
                .filter_map(|v| {
                    let id = s(v, "videoId");
                    (id.len() == 11
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)))
                    .then(|| {
                        (
                            format!("https://www.youtube.com/watch?v={id}"),
                            preview(s(v, "title"), 85),
                        )
                    })
                })
                .collect(),
        );
    }
}
pub(crate) struct Prepared {
    pub body: Value,
    pub text: String,
    pub command: bool,
}
impl App {
    pub(crate) fn music_allowed(&self) -> bool {
        self.call.as_ref().is_some_and(|call| {
            call.joined()
                && self.channels.iter().any(|c| {
                    c["code"] == call.code
                        && (self.access_rights.owner
                            || c["music_enabled"] != 0 && c["music_enabled"] != false)
                })
        })
    }
    pub(super) fn song_results(&mut self, ui: &mut eg::Ui, p: Palette) -> bool {
        let Some(search) = &self.options.song else {
            return true;
        };
        if !self.music_allowed()
            || self
                .call
                .as_ref()
                .is_none_or(|c| c.start != search.start || c.code != search.code)
        {
            return true;
        }
        ui.label(bold(preview(&search.query, 56), 15.));
        let mut sent = false;
        if let Some(rows) = &search.results {
            if rows.is_empty() {
                ui.label("No matching songs.");
            }
            for (url, label) in rows {
                if w::hand(ui.add(eg::Button::new(label).wrap())).clicked() {
                    self.emit("music-share", json!({"code":search.code,"url":url}));
                    sent = true;
                }
            }
        } else if search.waiting.elapsed() < Duration::from_secs(10) {
            ui.spinner();
        } else {
            ui.colored_label(p.muted, "Haven did not return any music results.");
        }
        if sent {
            self.inform("Sent to the call’s music queue.");
        }
        sent
    }
    fn local_command(&mut self, cmd: &str, arg: &str) -> Result<bool, String> {
        let dm = flag(&self.active, "is_dm");
        if dm && matches!(cmd, "schedule" | "poll" | "play" | "tts" | "break") {
            return Err("This command is for channels only.".into());
        }
        match cmd {
            "clear" => {
                self.messages.clear();
                self.feed = Default::default();
                self.inform("View cleared. Reopen the channel to reload messages.");
            }
            "nick" => {
                if arg.is_empty()
                    || arg.encode_utf16().count() > 32
                    || arg.chars().any(char::is_control)
                {
                    return Err("Enter a display name after /nick.".into());
                }
                self.emit("rename-user", json!({"username":arg}));
            }
            "tts:stop" => {
                self.feedback.stop_speech = true;
            }
            "gif" => {
                self.options.selection = 0..0;
                self.options.sheet = Some(Sheet::Gallery(gallery::Gallery::new(false, arg.into())));
            }
            "poll" => self.options.sheet = Some(Sheet::Poll(polls::Poll::new(arg))),
            "time" => {
                self.options.selection = 0..0;
                if arg.is_empty() {
                    self.options.sheet = Some(Sheet::Time(timestamps::Clock::new(0)));
                } else {
                    self.draft = timestamps::expression(arg, time::OffsetDateTime::now_utc())
                        .ok_or("Try /time 8pm, /time tomorrow 09:00 or /time +30m R.")?;
                    return Ok(true);
                }
            }
            "schedule" => {
                self.draft = arg.into();
                self.start_schedule();
                self.options.sheet = Some(Sheet::Schedule);
                return Ok(true);
            }
            "play" => {
                if !self.music_allowed() {
                    return Err("Join a call with music enabled first.".into());
                }
                if arg.is_empty() || arg.encode_utf16().count() > 500 {
                    return Err("Use /play with a song name or URL.".into());
                }
                let call = self.call.as_ref().ok_or("Join a call first.")?;
                if crate::media::external(arg).is_some() {
                    self.emit("music-share", json!({"code":call.code,"url":arg}));
                    self.inform("Sent to the call’s music queue.");
                } else {
                    if arg.encode_utf16().count() > 200 {
                        return Err("Use up to 200 characters to search.".into());
                    }
                    self.options.song = Some(Search {
                        code: call.code.clone(),
                        start: call.start,
                        query: arg.into(),
                        waiting: Instant::now(),
                        results: None,
                    });
                    self.options.sheet = Some(Sheet::Music);
                    self.emit("music-search", json!({"query":arg,"offset":0}));
                }
            }
            _ => return Ok(false),
        }
        self.draft.clear();
        self.nav.composer_focus = true;
        Ok(true)
    }
    pub(crate) fn prepare_post(&mut self) -> Result<Option<Prepared>, String> {
        let file = self.files.pending.is_some();
        if let Some(pending) = &self.files.pending {
            self.files
                .limits
                .check(pending, flag(&self.active, "is_dm"))?;
        }
        let mut delivery = self.options.delivery;
        let mut text = self.draft.trim().to_string();
        if text
            .get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case("@silent"))
            && text[7..].starts_with(char::is_whitespace)
        {
            text = text[7..].trim().to_string();
            delivery.silent = true;
        }
        if !self.text_post() && !text.is_empty() {
            return Err("This channel accepts media only.".into());
        }
        let mut command = false;
        if let Some((cmd, arg)) = parse(&text) {
            let dm = flag(&self.active, "is_dm");
            let bot = !dm
                && self.options.commands.list.iter().any(|b| {
                    b.channel == self.active["code"] && b.cmd.split(' ').next() == Some(&cmd)
                });
            let builtin = BUILTINS.iter().any(|v| v.0 == cmd);
            if builtin || bot {
                if file {
                    return Err("Remove the attachment before using a slash command.".into());
                }
                if self.local_command(&cmd, arg)? {
                    return Ok(None);
                }
                if matches!(cmd.as_str(), "spoiler" | "me" | "hug" | "break" | "tts")
                    && arg.is_empty()
                {
                    return Err(format!("Add text after /{cmd}."));
                }
                if cmd == "tts" && !self.channel_permission("use_tts") {
                    return Err("You cannot use text-to-speech here.".into());
                }
                if dm {
                    text = dm_transform(&cmd, arg, display(&self.identity))
                        .ok_or("This command is unavailable in direct messages.")?;
                } else {
                    if delivery.highlight || self.nav.reply.is_some() || bot && !delivery.plain() {
                        return Err("This command can’t carry the current reply or delivery options. Review them first.".into());
                    }
                    // A bot has no echo. A public transform echoes a different string.
                    // Neither should become an unconfirmed chat message with a retry.
                    command = true;
                }
            }
        }
        delivery.check(self, file)?;
        let mut body = json!({"code":self.active["code"],"content":text});
        delivery.apply(&mut body);
        if let Some((id, _)) =
            self.nav.quote.as_ref().filter(|(_, q)| {
                !command && !flag(&self.active, "is_dm") && text.contains(q.as_str())
            })
        {
            body["quoteOf"] = json!(id);
        }
        if let Some(reply) = &self.nav.reply {
            body["replyTo"] = reply["id"].clone();
        }
        Ok(Some(Prepared {
            body,
            text,
            command,
        }))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bot_names_are_scoped_and_cannot_shadow_builtins() {
        let list = bots(
            &json!({"commands":[{"command":"ping","channel_code":"a","bot_name":"First"},{"command":"ping","channel_code":"b","bot_name":"Second"},{"command":"roll","channel_code":"a"},{"command":"private"}]}),
        );
        assert_eq!(list.len(), 2);
        let mut app = App {
            active: json!({"code":"b"}),
            ..Default::default()
        };
        app.options.commands.list = list;
        let options = app.choices("/pi", false);
        assert_eq!(options.len(), 1);
        assert!(options[0].desc.starts_with("Second"));
        app.active["is_dm"] = json!(1);
        assert!(app.choices("/pi", false).is_empty());
        assert!(app.choices("/poll", false).is_empty());
    }
    #[test]
    fn command_picker_keeps_focus_across_clicks_and_reopens_after_dismissal() {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let mut app = App {
            active: json!({"code":"main"}),
            draft: "/ro".into(),
            ..Default::default()
        };
        app.nav.composer_focus = true;
        let render = |app: &mut App, events: Vec<eg::Event>| {
            let _ = ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(
                        eg::Pos2::ZERO,
                        eg::vec2(540., 480.),
                    )),
                    events,
                    ..Default::default()
                },
                |root| {
                    eg::Panel::bottom("draft").show_inside(root, |ui| {
                        app.input_bar(ui, Palette::default());
                    });
                },
            );
        };
        let key = |key| eg::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: eg::Modifiers::NONE,
        };
        for _ in 0..4 {
            render(&mut app, vec![]);
        }
        assert_eq!(app.options.slash.prefix, "/ro");
        render(&mut app, vec![key(eg::Key::Escape)]);
        assert!(app.options.slash.hidden);
        app.draft.push('x');
        render(&mut app, vec![]);
        app.draft.pop();
        render(&mut app, vec![]);
        assert!(!app.options.slash.hidden);
        let pos = app.options.anchor.unwrap().left_top() + eg::vec2(72., -40.);
        for pressed in [true, false] {
            render(
                &mut app,
                vec![
                    eg::Event::PointerMoved(pos),
                    eg::Event::PointerButton {
                        pos,
                        button: eg::PointerButton::Primary,
                        pressed,
                        modifiers: eg::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.draft, "/roll ");
        assert!(!app.outbox.has_work());
        assert!(ctx.memory(|mem| mem.has_focus(app.composer_id())));
        render(&mut app, vec![]);
        app.draft = "/".into();
        render(&mut app, vec![]);
        render(&mut app, vec![key(eg::Key::ArrowDown)]);
        assert_eq!(app.options.slash.index, 1);
        assert!(ctx.memory(|mem| mem.has_focus(app.composer_id())));
        render(&mut app, vec![key(eg::Key::Tab)]);
        assert_eq!(app.draft, "/spoiler ");
    }
    #[test]
    fn complete_bot_subcommands_without_sending_or_duplicating_the_typed_prefix() {
        let (tx, mut rx) = crate::protocol::commands();
        let mut app = App {
            tx: Some(tx),
            active: json!({"code":"a"}),
            ..Default::default()
        };
        app.options.commands.list = bots(&json!({"commands":[
            {"command":"music queue","channel_code":"a"},
            {"command":"music add2","channel_code":"a"},
            {"command":"music queue","channel_code":"b"},
            {"command":"roll play","channel_code":"a"},
            {"command":"music bad cmd","channel_code":"a"},
            {"command":"music !!","channel_code":"a"},
            {"command":"music a\nwho","channel_code":"a"}
        ]}));
        assert_eq!(app.options.commands.list.len(), 3);
        assert_eq!(app.choices("/music ", false).len(), 2);
        app.draft = "/music q".into();
        let choices = app.choices(&app.draft, false);
        assert_eq!(choices.len(), 1);
        app.use_command(&eg::Context::default(), &choices[0]);
        assert_eq!(app.draft, "/music queue ");
        assert!(rx.try_recv().is_err());
        app.draft.push_str("retry");
        app.submit();
        assert_eq!(rx.try_recv().unwrap().1["content"], "/music queue retry");
        assert!(!app.outbox.has_work());
    }
    #[test]
    fn native_commands_are_not_chat_posts_and_transforms_do_not_create_false_retries() {
        let (tx, mut rx) = crate::protocol::commands();
        let mut app = App {
            tx: Some(tx),
            active: json!({"code":"a"}),
            ..Default::default()
        };
        app.draft = "/poll Lunch?".into();
        app.submit();
        assert!(matches!(app.options.sheet, Some(Sheet::Poll(_))));
        app.draft = "/tts:stop".into();
        app.submit();
        assert!(app.feedback.stop_speech);
        assert!(rx.try_recv().is_err());
        app.draft = "/roll 2d6".into();
        app.submit();
        let (event, payload) = rx.try_recv().unwrap();
        assert_eq!(event, "send-message");
        assert_eq!(payload["content"], "/roll 2d6");
        assert!(!app.outbox.has_work());
        app.draft = "hello 💡".into();
        app.submit();
        assert_eq!(rx.try_recv().unwrap().1["content"], "hello 💡");
        assert!(app.outbox.has_work());
    }
    #[test]
    fn dm_transform_and_command_syntax() {
        assert_eq!(
            dm_transform("me", "waves", "Robin").unwrap(),
            "_Robin waves_"
        );
        assert_eq!(
            dm_transform("spoiler", "line\ntwo", "A").unwrap(),
            "||line\ntwo||"
        );
        assert_eq!(parse("/Hug  Sky"), Some(("hug".into(), "Sky")));
        assert!(parse("/usr/bin/example").is_none());
        assert!(dm_transform("ping", "text", "A").is_none());
    }
}

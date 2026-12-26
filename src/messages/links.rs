//! Web and mobile Haven links stay on the signed-in server. Resolve the
//! destination again on click, after any permission or membership changes.
use super::*;
use crate::chat::public_channel;

fn valid(code: &str) -> bool {
    (1..=64).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
fn link(host: &str, code: &str, id: Option<i64>) -> Option<String> {
    if !valid(code) {
        return None;
    }
    let origin = crate::protocol::origin(host).ok()?;
    let mut url = format!("{origin}/app.html?channel={code}");
    if let Some(id) = id {
        if !(1..=i64::from(i32::MAX)).contains(&id) {
            return None;
        }
        url.push_str(&format!("&message={id}"));
    }
    Some(url)
}
pub(crate) fn destination(host: &str, url: &str) -> Option<(String, Option<i64>)> {
    if !url.starts_with(host) || host.is_empty() || url.len() > 2048 {
        return None;
    }
    let url = url::Url::parse(url).ok()?;
    if url.origin().ascii_serialization() != host
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.path(), "/" | "/app" | "/app.html" | "/index.html")
    {
        return None;
    }
    let id = |raw: &str| raw.parse::<i32>().ok().filter(|n| *n > 0).map(i64::from);
    if url.query().is_some() {
        let mut room = None;
        let mut message = None;
        for (k, v) in url.query_pairs() {
            match k.as_ref() {
                "channel" if room.is_none() && valid(&v) => room = Some(v.into_owned()),
                "message" if message.is_none() => message = Some(id(&v)?),
                _ => return None,
            }
        }
        return Some((room?, message));
    }
    let mut parts = url.fragment()?.split('/');
    let code = parts.next()?;
    if code.len() != 8 || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let message = if let Some(v) = parts.next() {
        Some(id(v)?)
    } else {
        None
    };
    parts
        .next()
        .is_none()
        .then(|| (code.to_ascii_lowercase(), message))
}
impl App {
    pub(crate) fn update_channel_tags(&mut self) {
        self.media.channel_tags.clear();
        for ch in &self.channels {
            if !public_channel(ch, &self.channels) || flag(ch, "is_category") {
                continue;
            }
            let name = s(ch, "name")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("_")
                .to_lowercase();
            if name.is_empty() || name.len() > 256 {
                continue;
            }
            if let Some(url) = link(&self.host, s(ch, "code"), None) {
                // An ambiguous tag cannot pick between two rooms with the same name.
                self.media
                    .channel_tags
                    .entry(name)
                    .and_modify(|v| v.clear())
                    .or_insert(url);
            }
        }
    }
    pub(crate) fn share_link(&self, ch: &Value, id: Option<i64>) -> Option<String> {
        if self.prefs.streamer
            || !public_channel(ch, &self.channels)
            || !self.channels.iter().any(|c| {
                c["code"] == ch["code"] && c["id"] == ch["id"] && public_channel(c, &self.channels)
            })
        {
            return None;
        }
        link(&self.host, s(ch, "code"), id)
    }
    pub(crate) fn follow_haven_links(&mut self, ctx: &eg::Context) {
        if !self.connected || self.host.is_empty() {
            return;
        }
        let mut target = None;
        ctx.output_mut(|out| {
            out.commands.retain(|command| {
                if let eg::OutputCommand::OpenUrl(open) = command {
                    if let Some(parsed) = destination(&self.host, &open.url) {
                        target = Some(parsed);
                        return false;
                    }
                }
                true
            })
        });
        let Some((code, id)) = target else { return };
        if self.prefs.streamer {
            self.status = "Leave Streamer Mode to follow a message link.".into();
            return;
        }
        let room = self
            .channels
            .iter()
            .find(|ch| ch["code"] == code && !flag(ch, "is_category") && !flag(ch, "is_dm"));
        let Some(room) = room.cloned() else {
            self.status = "That channel is unavailable.".into();
            return;
        };
        if self.active["code"] == code
            && self.active["id"] == room["id"]
            && self.retry.is_none()
            && (!flag(&room, "is_nsfw") || self.nav.nsfw)
        {
            if let Some(id) = id {
                self.filter.clear();
                self.nav.lookup = None;
                self.history(None, Some(id));
            }
        } else {
            self.select_around(room, id);
        }
        ctx.request_repaint();
    }
    pub(crate) fn post_link(&self, m: &Value) -> Option<String> {
        if !crate::inbox::valid(m) {
            return None;
        }
        self.share_link(&self.active, Some(m["id"].as_i64()?))
    }
    pub(super) fn can_quote(&self, m: &Value) -> bool {
        !self.prefs.streamer
            && self.can_post()
            && self.text_post()
            && crate::inbox::valid(m)
            && !s(m, "content").is_empty()
            && !s(m, "content").contains("/uploads/")
    }
    pub(super) fn quote(&mut self, m: &Value) {
        if !self.can_quote(m) {
            return;
        }
        let author = preview(s(m, "username"), 64);
        let text = dm::readable(m);
        let mut quote = format!("{author} wrote\n");
        for line in text.lines() {
            quote.push_str("> ");
            quote.push_str(line);
            quote.push('\n');
        }
        // Quoted words must not ping everyone a second time.
        let quote = quote.replace('@', "@\u{200b}");
        if !self.draft.is_empty() && !self.draft.ends_with('\n') {
            self.draft.push('\n')
        }
        self.draft.push_str(&quote);
        self.nav.quote = m["id"].as_i64().map(|id| (id, quote.trim_end().to_owned()));
        self.nav.composer_focus = true;
    }
    pub(crate) fn ping_option(&mut self, ui: &mut eg::Ui, p: Palette) {
        let muted = self.nav.no_reply_ping;
        let label = if muted {
            "Reply ping off · turn on"
        } else {
            "Notify the author · turn off"
        };
        if w::tool(
            ui,
            p,
            if muted { i::BELL_OFF } else { i::BELL },
            label,
            !muted,
        )
        .clicked()
        {
            self.nav.no_reply_ping = !muted;
            self.emit("reply-ping", json!({"on":muted}));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const HOST: &str = "https://chat.example";
    #[test]
    fn links_are_origin_bound_and_must_not_include_authority_secrets_or_invalid_ids() {
        let target = link(HOST, "demo-1", Some(777)).unwrap();
        assert_eq!(
            destination(HOST, &target),
            Some(("demo-1".into(), Some(777)))
        );
        assert_eq!(
            destination(HOST, "https://chat.example/#Aa01BE12/63"),
            Some(("aa01be12".into(), Some(63)))
        );
        for url in [
            "https://chat.example.evil.test/app?channel=ok",
            "https://chat.example/login?channel=ok",
            "https://chat.example/app?channel=ok&message=-1",
            "https://chat.example/app?channel=ok&token=secret",
            "https://chat.example/#invalid",
        ] {
            assert!(destination(HOST, url).is_none())
        }
        assert!(link("https://user:pass@chat.example", "abc", Some(2)).is_none());
    }
    #[test]
    fn a_link_opens_inside_the_current_session_and_quotes_preserve_drafts() {
        let ctx = eg::Context::default();
        let ch = json!({"id":1,"name":"Game night","code":"demo"});
        let mut app = App {
            connected: true,
            host: HOST.into(),
            active: ch.clone(),
            channels: vec![ch],
            draft: "My draft".into(),
            ..Default::default()
        };
        let post = json!({"id":18,"username":"Maya","content":"@Ellis\nRight?"});
        app.update_channel_tags();
        assert!(app.media.channel_tags.contains_key("game_night"));
        ctx.open_url(eg::OpenUrl::new_tab(app.post_link(&post).unwrap()));
        ctx.open_url(eg::OpenUrl::new_tab("https://other.example/"));
        app.follow_haven_links(&ctx);
        assert_eq!(app.nav.anchor, Some(18));
        assert_eq!(ctx.output(|o| o.commands.len()), 1);
        app.quote(&post);
        assert!(app
            .draft
            .starts_with("My draft\nMaya wrote\n> @\u{200b}Ellis\n> Right?"));
        assert_eq!(app.prepare_post().unwrap().unwrap().body["quoteOf"], 18);
        app.draft = "different".into();
        assert!(app.prepare_post().unwrap().unwrap().body["quoteOf"].is_null());
        app.channels[0]["is_private"] = json!(true);
        assert!(app.post_link(&post).is_none());
        app.update_channel_tags();
        assert!(app.media.channel_tags.is_empty());
    }
}

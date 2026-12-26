//! Account-scoped group DM state. Never publish on restore, key mismatch,
//! missing replies or a conflicting change by another device.
use super::{signed::*, *};

#[derive(Default)]
pub(super) struct Groups {
    signing: Option<SecretKey>,
    known_empty: bool,
    probed: bool,
    registering: Option<(String, Instant)>,
    trust: HashMap<i64, String>,
    room: Room,
}
#[derive(Default)]
struct Room {
    code: String,
    id: i64,
    list: Option<Value>,
    rows: Option<Value>,
    dirty: bool,
    current: u32,
    loaded: HashMap<u32, Epoch>,
    send: bool,
    rotate: bool,
    members: Roster,
    changed: Option<i64>,
    notice: &'static str,
    last: Option<(i64, String)>,
}
impl Identity {
    pub(super) fn group_signing_ready(&self) -> bool {
        self.local.is_some() && self.groups.signing.is_some()
    }

    /// An interaction is addressed privately to the bot even when its
    /// original post was sent to an entire verified group.
    pub(crate) fn bot_cipher(&self, ch: &Value, id: i64) -> Option<Cipher> {
        if !flag(ch, "is_dm") || id <= 0 || id == self.own || self.pending.contains_key(&id) {
            return None;
        }
        if flag(ch, "is_group") {
            self.groups.sending(ch)?;
            let member = self.groups.room.members.get(&id)?;
            Cipher::pair(self.local.as_ref()?, &member.ecdh).ok()
        } else if ch["dm_target"]["id"] == id {
            self.cipher(ch).cloned()
        } else {
            None
        }
    }
}
impl Groups {
    fn matches(&self, ch: &Value) -> bool {
        flag(ch, "is_dm")
            && flag(ch, "is_group")
            && ch["code"] == self.room.code
            && ch["id"] == self.room.id
            && self.room.id > 0
    }
    pub(super) fn history(&self, ch: &Value, e: u32) -> Option<&Cipher> {
        if !self.matches(ch) {
            return None;
        }
        Some(&self.room.loaded.get(&e)?.key)
    }
    pub(super) fn sending(&self, ch: &Value) -> Option<&Cipher> {
        if !self.room.send || self.signing.is_none() {
            return None;
        }
        self.history(ch, self.room.current)
    }
    pub(super) fn encrypt(&self, ch: &Value, own: i64, text: &str) -> Result<String> {
        self.sending(ch).ok_or(INTEGRITY)?;
        let r = &self.room;
        r.loaded.get(&r.current).ok_or(INVALID)?.encrypt(
            r.id,
            own,
            self.signing.as_ref().ok_or(INVALID)?,
            r.last.as_ref().map(|(_, h)| h.as_str()),
            text,
        )
    }
    pub(super) fn reason(&self) -> &str {
        if !self.probed || self.registering.is_some() {
            return "Checking your signing key…";
        }
        if self.signing.is_none() {
            if self.known_empty {
                return "Set up signing to use group messages.";
            }
            return "Couldn’t restore your group signing key. Check your original device.";
        }
        if self.room.changed.is_some() {
            return "A group member’s keys changed. Review them before sending.";
        }
        if self.room.rotate {
            return "The membership changed. Share a new group key to continue.";
        }
        if !self.room.notice.is_empty() {
            return self.room.notice;
        }
        if self.room.send {
            "Group key verified."
        } else {
            "Checking group membership and keys…"
        }
    }
}

impl Identity {
    fn probe_signing(&mut self) {
        let Some(local) = &self.local else { return };
        let Some(v) = &self.backup else { return };
        if self.groups.probed || v["state"] != "present" {
            return;
        }
        let g = &mut self.groups;
        g.probed = true;
        g.trust = fs::read(self.path.with_extension("signing.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if public(&v["publicKey"]).ok() != Some(local.public_key()) {
            return;
        }
        g.known_empty = v.get("signingKey") == Some(&Value::Null)
            && v.get("signingBackup") == Some(&Value::Null);
        g.signing = signing_restore(local, v).ok();
        g.room.dirty = true;
    }
    fn sign_up(&mut self) -> Result<Value> {
        let g = &mut self.groups;
        if !g.known_empty || g.signing.is_some() || g.registering.is_some() {
            return Err(INVALID);
        }
        let key = SecretKey::from_slice(&*Zeroizing::new(random::<32>()?)).map_err(|_| INVALID)?;
        let backup = signing_backup(self.local.as_ref().ok_or(INVALID)?, &key)?;
        let rid = URL_SAFE_NO_PAD.encode(random::<18>()?);
        g.registering = Some((rid.clone(), Instant::now()));
        Ok(json!({"jwk":jwk(&key.public_key()),"backup":backup,"rid":rid,"force":false}))
    }
    fn remember_group_member(&mut self, id: i64, m: Member, accept: bool) -> Result<()> {
        let fingerprint = fingerprint(&m.signing);
        if !accept
            && (self
                .pins
                .get(&id)
                .is_some_and(|k| *k != super::fingerprint(&m.ecdh))
                || self
                    .groups
                    .trust
                    .get(&id)
                    .is_some_and(|k| *k != fingerprint))
        {
            return Err(INTEGRITY);
        }
        self.peer(id, m.ecdh, accept);
        if self.groups.trust.get(&id) != Some(&fingerprint) {
            self.groups.trust.insert(id, fingerprint);
            if fs::write(
                self.path.with_extension("signing.json"),
                serde_json::to_vec(&self.groups.trust).unwrap_or_default(),
            )
            .is_err()
            {
                self.notice = "Could not remember this contact’s signing key locally.".into();
            }
        }
        Ok(())
    }
    fn update_room(&mut self) -> Result<()> {
        let r = &mut self.groups.room;
        r.send = false;
        r.rotate = false;
        r.changed = None;
        r.notice = "";
        let (Some(list), Some(rows)) = (&r.list, &r.rows) else {
            return Ok(());
        };
        if number(&list["id"])? != r.id || epoch(&list["epoch"])? != epoch(&rows["currentEpoch"])? {
            return Err("The group changed. Refresh keys to load its new membership.");
        }
        let members = roster(&list["members"], false)
            .map_err(|_| "Waiting for every member to set up group messages.")?;
        let mine = Member {
            ecdh: self.local.as_ref().ok_or(INVALID)?.public_key(),
            signing: self.groups.signing.as_ref().ok_or(INVALID)?.public_key(),
        };
        if members.get(&self.own) != Some(&mine) {
            return Err("Your group keys don’t match. Refresh keys before continuing.");
        }
        r.members = members.clone();
        for (&id, &m) in &members {
            if id != self.own && self.remember_group_member(id, m, false).is_err() {
                self.groups.room.changed = Some(id);
                return Ok(());
            }
        }
        let g = &mut self.groups;
        let r = &mut g.room;
        let rows = r.rows.as_ref().ok_or(INVALID)?;
        r.current = epoch(&rows["currentEpoch"])?;
        let local = self.local.as_ref().ok_or(INVALID)?;
        let keys = rows["keys"].as_array().ok_or(INVALID)?;
        let trusted = |id: i64, member: &Member| {
            if id == self.own {
                *member == mine
            } else {
                self.pins.get(&id) == Some(&fingerprint(&member.ecdh))
                    && g.trust.get(&id) == Some(&fingerprint(&member.signing))
            }
        };
        let load = |row: &Value| -> Result<Epoch> {
            let e = epoch(&row["epoch"])?;
            if e == 0 || e > r.current {
                return Err(INTEGRITY);
            }
            let snapshot = roster(&row["roster"], true)?;
            let publisher = number(&row["publishedBy"])?;
            let wrapper = number(&row["wrappedBy"])?;
            if snapshot.get(&self.own) != Some(&mine)
                || !trusted(publisher, snapshot.get(&publisher).ok_or(INTEGRITY)?)
            {
                return Err(INTEGRITY);
            }
            let m = members
                .get(&wrapper)
                .or_else(|| snapshot.get(&wrapper))
                .ok_or(INVALID)?;
            if !trusted(wrapper, m) {
                return Err(INTEGRITY);
            }
            let wrapper = m.ecdh;
            Epoch::receive(r.id, local, &wrapper, snapshot, row)
        };
        for row in keys.iter().rev().take(128) {
            if let Ok(key) = load(row) {
                let e = epoch(&row["epoch"])?;
                if r.loaded.get(&e).is_some_and(|k| k.key.id() != key.key.id()) {
                    return Err("Conflicting group keys. Please verify with another member.");
                }
                r.loaded.insert(e, key);
            }
        }
        r.rotate = rows["needsRotation"] == true;
        r.send = rows["needsRotation"] == false
            && r.loaded
                .get(&r.current)
                .is_some_and(|k| k.members == members);
        if !r.send && !r.rotate {
            return Err("No verified group key. Ask another member to share it, then refresh.");
        }
        Ok(())
    }
    fn publication(&self, ch: &Value) -> Result<Value> {
        let g = &self.groups;
        let r = &g.room;
        if !g.matches(ch) || !r.rotate || r.changed.is_some() || r.dirty {
            return Err(INVALID);
        }
        let mut body = Epoch::publish(
            r.id,
            r.current.checked_add(1).ok_or(INVALID)?,
            self.own,
            self.local.as_ref().ok_or(INVALID)?,
            g.signing.as_ref().ok_or(INVALID)?,
            &r.members,
        )?;
        body["code"] = json!(r.code);
        Ok(body)
    }
}

impl Room {
    fn read(&mut self, m: &mut Value) {
        if !flag(m, "_opened") && !flag(m, "_group_notice") && m.is_object() {
            let raw = s(m, "content");
            let opened = (|| -> Result<Option<(u32, String)>> {
                let v = envelope(raw).ok_or(INTEGRITY)?;
                let e = epoch(&v["e"])?;
                let Some(key) = self.loaded.get(&e) else {
                    return Ok(None);
                };
                let sender = number(&m["user_id"])?;
                let text = key.decrypt(self.id, sender, &v)?;
                let id = m["id"].as_i64().unwrap_or_default();
                if id > 0 && self.last.as_ref().is_none_or(|(last, _)| id >= *last) {
                    self.last = Some((id, STANDARD.encode(Sha256::digest(raw.as_bytes()))));
                }
                Ok(Some((e, text)))
            })();
            match opened {
                Ok(Some((e, text))) => {
                    m["content"] = Value::String(text);
                    m["_epoch"] = json!(e);
                    m["_opened"] = json!(true);
                    m["_unverified"] = json!(false);
                    crate::bots::unpack(m);
                }
                Err(_) => m["_unverified"] = json!(true),
                Ok(None) => {}
            }
        }
        if let Some(reply) = m.get_mut("replyContext").filter(|v| v.is_object()) {
            self.read(reply)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Choice {
    SignUp,
    Refresh,
    Publish,
    Accept(i64),
}

impl Identity {
    pub(super) fn group_panel(&self, ui: &mut eg::Ui, p: Palette, group: bool) -> Option<Choice> {
        let g = &self.groups;
        if !group && !g.known_empty && g.signing.is_none() {
            return None;
        }
        ui.separator();
        ui.label(bold("Group messages", 16.));
        if group || g.signing.is_none() {
            ui.colored_label(p.secondary, g.reason());
        }
        if g.known_empty && g.registering.is_none() {
            ui.label("Create a separate signing key for groups. A backup protected by your encryption key will be saved on this server.");
            if ui.button("Set up group signing").clicked() {
                return Some(Choice::SignUp);
            }
        }
        if let Some(signer) = &g.signing {
            ui.collapsing("Your signing fingerprint", |ui| {
                let fp = fingerprint(&signer.public_key());
                ui.add(
                    eg::Label::new(eg::RichText::new(&fp).monospace())
                        .wrap()
                        .selectable(true),
                );
                if ui.button("Copy fingerprint").clicked() {
                    ui.ctx().copy_text(fp)
                }
            });
        }
        if !group {
            return None;
        }
        let r = &g.room;
        if let Some((id, m)) = r.changed.and_then(|id| r.members.get(&id).map(|m| (id, m))) {
            let name = r
                .list
                .as_ref()
                .and_then(|v| v["members"].as_array())
                .and_then(|l| l.iter().find(|v| v["id"] == id))
                .map(|v| s(v, "username"))
                .unwrap_or("member");
            ui.colored_label(
                p.danger,
                format!(
                    "Confirm both keys with {} on a trusted call.",
                    crate::chat::preview(name, 28)
                ),
            );
            let code = safety(&self.local.as_ref()?.public_key(), &m.ecdh);
            ui.label("Direct message verification code");
            ui.add(
                eg::Label::new(eg::RichText::new(code).monospace())
                    .wrap()
                    .selectable(true),
            );
            ui.label("Their signing fingerprint");
            ui.add(
                eg::Label::new(eg::RichText::new(fingerprint(&m.signing)).monospace())
                    .wrap()
                    .selectable(true),
            );
            if ui.button("I verified both keys").clicked() {
                return Some(Choice::Accept(id));
            }
        }
        if r.rotate {
            let names = r
                .list
                .as_ref()?
                .get("members")?
                .as_array()?
                .iter()
                .map(|m| crate::chat::preview(s(m, "username"), 22))
                .collect::<Vec<_>>()
                .join(", ");
            ui.label(format!(
                "New messages will be visible to {}",
                crate::chat::preview(&names, 260)
            ));
            if ui.button("Share a new group key").clicked() {
                return Some(Choice::Publish);
            }
        }
        None
    }
}

impl App {
    pub(super) fn group_action(&mut self, choice: Choice) -> Result<()> {
        match choice {
            Choice::SignUp => {
                let body = self.dm.sign_up()?;
                self.emit("publish-signing-key", body);
            }
            Choice::Refresh => {
                self.dm.groups.registering = None;
                self.emit("get-encrypted-key", json!({}));
                self.request_partner();
            }
            Choice::Publish => {
                let body = self.dm.publication(&self.active)?;
                let r = &mut self.dm.groups.room;
                r.rotate = false;
                r.notice = "Waiting for Haven to confirm the new group key…";
                self.emit("publish-group-epoch", body)
            }
            Choice::Accept(id) => {
                let r = &self.dm.groups.room;
                if r.changed != Some(id) {
                    return Err(INTEGRITY);
                }
                let m = *r.members.get(&id).ok_or(INVALID)?;
                self.dm.remember_group_member(id, m, true)?;
                self.dm.groups.room.dirty = true;
            }
        }
        Ok(())
    }
    pub(super) fn request_group(&mut self) {
        let r = &mut self.dm.groups.room;
        let old = std::mem::take(r);
        if !flag(&self.active, "is_group")
            || !flag(&self.active, "is_dm")
            || self.groups.leaving(s(&self.active, "code"))
        {
            return;
        }
        r.code = s(&self.active, "code").into();
        r.id = self.active["id"].as_i64().unwrap_or_default();
        if r.id == old.id && r.code == old.code {
            r.last = old.last;
        }
        let data = json!({"code":r.code,"sinceEpoch":0});
        self.emit("get-group-roster", data.clone());
        self.emit("get-group-keys", data);
    }
    pub(super) fn group_packet(&mut self, event: &str, v: &Value) {
        let here = flag(&self.active, "is_group") && self.active["code"] == v["code"];
        match event {
            "encrypted-key-result" if self.dm.local.is_some() && v["state"] == "present" => {
                self.dm.backup = Some(v.clone());
                self.dm.groups.probed = false;
                self.dm.probe_signing();
            }
            "signing-key-published" | "signing-key-conflict"
                if self
                    .dm
                    .groups
                    .registering
                    .as_ref()
                    .is_some_and(|(rid, _)| v["rid"] == *rid) =>
            {
                self.dm.groups.registering = None;
                self.dm.groups.known_empty = false;
                self.emit("get-encrypted-key", json!({}));
                self.request_group();
            }
            "group-dm-opened" => {
                self.nav.pending = s(v, "code").into();
                self.emit("get-channels", json!({}));
            }
            "group-dm-member-joined" | "group-dm-member-left" | "group-dm-updated" => {
                if here {
                    self.request_group();
                }
                self.emit("get-channels", json!({}));
            }
            "group-dm-left" | "group-dm-deleted" => {
                // The server has already revoked our membership. Never ask for
                // a new roster or group keys in response to our own departure.
                if here {
                    self.select(Value::Null);
                }
                self.emit("get-channels", json!({}));
            }
            "group-epoch-published" | "group-key-rewrapped" | "group-epoch-conflict" if here => {
                self.request_group()
            }
            "group-roster" | "group-keys" if here => {
                let r = &mut self.dm.groups.room;
                if event == "group-roster" {
                    r.list = Some(v.clone())
                } else {
                    r.rows = Some(v.clone())
                }
                r.send = false;
                r.dirty = true;
            }
            _ => {}
        }
    }
    pub(super) fn prepare_group(&mut self) {
        self.dm.probe_signing();
        if self
            .dm
            .groups
            .registering
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(15))
        {
            self.dm.groups.registering = None;
            self.dm.groups.known_empty = false;
            self.dm.notice = "No confirmation. Refresh keys to check your signing backup.".into();
        }
        if !self.dm.groups.room.dirty
            || !self.dm.groups.matches(&self.active)
            || self.dm.groups.signing.is_none()
        {
            return;
        }
        self.dm.groups.room.dirty = false;
        if let Err(e) = self.dm.update_room() {
            self.dm.groups.room.notice = e;
        }
        self.dm.dirty = true;
    }
    pub(super) fn reveal_group(&mut self) {
        if !self.dm.groups.matches(&self.active) {
            return;
        }
        for m in self
            .messages
            .iter_mut()
            .chain(self.nav.pins.iter_mut().flatten())
        {
            if !crate::messages::burn_hidden(m, &self.identity["id"]) {
                if flag(m, "ephemeral")
                    && flag(m, "bot")
                    && m["id"].as_i64().is_some_and(|v| v < 0)
                    && m["recipient_id"] == self.identity["id"]
                {
                    if let Some(cipher) = m["user_id"]
                        .as_i64()
                        .and_then(|id| self.dm.bot_cipher(&self.active, id))
                    {
                        reveal(m, &cipher);
                    }
                } else {
                    self.dm.groups.room.read(m);
                }
            }
        }
    }
    #[cfg(test)]
    pub fn fixture_signer(&mut self) -> bool {
        self.prepare_group();
        if self.dm.groups.known_empty && self.dm.groups.registering.is_none() {
            self.group_action(Choice::SignUp).unwrap();
        }
        self.dm.groups.signing.is_some()
    }
    #[cfg(test)]
    pub fn fixture_share(&mut self) {
        if self.dm.groups.room.rotate {
            self.group_action(Choice::Publish).unwrap()
        }
    }
}

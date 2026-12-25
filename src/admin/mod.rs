//! Server administration lives on each authenticated App, never on Desktop.
//! Consequently a permission refresh, disconnect or sign-out can drop every
//! privileged result and pending edit before the next frame.
mod access;
mod fields;
mod form;
pub(crate) mod library;
mod operations;
mod roles;
mod tools;
pub(crate) mod warnings;
use crate::{
    chat::preview,
    eg, flag, icons as i,
    people::display,
    s,
    theme::{bold, Palette},
    widgets as w, App, Value, R,
};
pub use access::Access;
use serde_json::json;
use std::time::{Duration, Instant};

macro_rules! pages {
    ($($page:ident, $label:literal, $icon:ident, $hint:literal;)*)=>{
        #[derive(PartialEq, Eq, Clone, Copy, Hash, Debug)]
        pub enum Section { $($page,)* }
        impl Section {
            pub const ALL:&[Self]=&[$(Self::$page,)*];
            pub fn info(self)->(&'static str,char,&'static str) {
                match self { $( Self::$page=>($label,i::$icon,$hint), )* }
            }
        }
    }
}
pages! {
    Branding, "Overview", GLOBE, "Server identity, sign-in and welcome";
    Community,"Channels & chat", MESSAGES_SQUARE,"Visibility, layout, limits and joining";
    Layout, "Manage channels", SQUARE_STACK, "Move channels, edit tags and types, manage role gates and join codes";
    Members, "Members", USERS_ROUND, "Find members and moderate the server";
    Roles, "Roles", SHIELD_CHECK, "Role levels, permissions and membership";
    Invites, "Invite links", LINK_2, "Create, pause or revoke links";
    Allowlist, "Registration list", USER_ROUND_CHECK,"Manage approved usernames";
    Automatic, "AutoMod", BOT, "Filter links and protect new members";
    Registration, "Access & security", LOCK_KEYHOLE, "Guests, registration and sign-in";
    Uploads, "Media & uploads", UPLOAD, "Size limits, file types and GIFs";
    Emoji, "Custom emoji", SMILE, "Add or remove server emoji";
    Stickers, "Stickers", IMAGES, "Manage sticker packs";
    Sounds, "Soundboard", AUDIO_WAVEFORM, "Manage the shared sound library";
    Tags, "Upload tags", TAGS, "Organise file tags";
    Badges, "Badges", BADGE_CHECK, "Member awards and badge details";
    Bots, "Bot accounts", BOT, "Create bots, manage creators and rotate tokens";
    Webhooks, "Webhooks", TOWER_CONTROL, "Create, edit and manage incoming webhooks";
    Cases, "Moderation", SHIELD_CHECK,"Warnings, notes, appeals and retained messages";
    Audit, "Audit log", FILE_TEXT, "Review recent actions";
    Bridge, "Discord bridge", GIT_FORK,"Configure Ferry, channel pairings and relay permissions";
    Import, "Import history", FOLDER_INPUT,"Bring selected Discord channels into Haven from an export or Ferry";
    Extensions, "Server extensions", SQUARE_STACK,"Check, update or roll back distributed plugins and themes";
    Logging, "Server policies", SLIDERS_HORIZONTAL, "Logging, away status and updates";
    Network, "Connectivity", WIFI, "Voice, notifications and image proxy";
    Storage, "Backups & cleanup", FOLDER_OPEN, "Automatic backups and file retention";
}
impl Section {
    pub fn matches(self, query: &str, access: &Access) -> bool {
        let (label, _, hint) = self.info();
        [label, hint]
            .iter()
            .any(|v| v.to_lowercase().contains(query))
            || fields::FIELDS
                .iter()
                .any(|f| f.page == self && f.allowed(access) && f.matches(query))
    }
    fn has_fields(self) -> bool {
        fields::FIELDS.iter().any(|f| f.page == self)
    }
}

#[derive(Default)]
pub struct State {
    invite_cap: u32,
    form: form::Form,
    tools: tools::Tools,
    ops: Option<Box<operations::Operations>>,
}
impl State {
    pub fn waiting(&self) -> bool {
        self.form.waiting()
            || self.tools.waiting()
            || self.ops.as_ref().is_some_and(|ops| ops.waiting())
    }
    pub fn dirty(&self) -> bool {
        self.form.dirty() || self.tools.dirty() || self.ops.as_ref().is_some_and(|ops| ops.dirty())
    }
    pub fn reset(&mut self) {
        self.form.discard();
        self.tools = Default::default();
        self.ops = None;
    }
    pub fn response(&mut self, access: &Access, id: u64, data: Value) {
        if self.form.relay_response(access, id, &data) {
            return;
        }
        if !self
            .ops
            .as_mut()
            .is_some_and(|ops| ops.response(access, id, &data))
        {
            self.tools.response(access, id, data);
        }
    }
}
impl App {
    pub fn admin_packet(&mut self, event: &str, data: &Value) {
        self.refresh_authority(event, data);
        let rights = &self.access_rights;
        if !rights.any() {
            return;
        }
        if event == "server-settings"
            || (event == "server-setting-changed" && data["key"] == "max_invite_uses")
        {
            self.admin.invite_cap = s(
                data,
                if event == "server-settings" {
                    "max_invite_uses"
                } else {
                    "value"
                },
            )
            .parse::<u32>()
            .unwrap_or_default()
            .min(100_000);
        }
        if let Some(ops) = &mut self.admin.ops {
            ops.packet(rights, event, data);
        }
        self.admin.form.packet(rights, event, data);
        self.admin.tools.packet(rights, event, data);
    }
    pub fn admin_footer(&mut self, ui: &mut eg::Ui, p: Palette) {
        if !self.can_admin() {
            return;
        }
        let mut form = std::mem::take(&mut self.admin.form);
        form.footer(ui, p, self);
        self.admin.form = form;
    }
    pub fn admin_page(&mut self, ui: &mut eg::Ui, p: Palette, section: Section, query: &str) {
        if self.prefs.streamer || !self.can_admin() || !self.access_rights.permits(section) {
            return;
        }
        let mut state = std::mem::take(&mut self.admin);
        if section.has_fields() {
            state.form.ui(ui, p, self, section, query);
        }
        if matches!(
            section,
            Section::Layout
                | Section::Cases
                | Section::Bots
                | Section::Webhooks
                | Section::Extensions
                | Section::Import
                | Section::Bridge
        ) {
            state
                .ops
                .get_or_insert_with(Default::default)
                .ui(ui, p, self, section);
        } else if section == Section::Sounds {
            ui.label("Add a clip, trim it or change its volume for everyone on this server.");
            ui.add_space(6.);
            if w::labeled(ui, p, i::AUDIO_LINES, "Open soundboard", true, 202., 37.).clicked() {
                self.board.open_list();
            }
        } else {
            state.tools.ui(ui, p, self, section, state.invite_cap);
        }
        self.admin = state;
    }
    pub fn admin_pending(&self) -> bool {
        self.admin.form.has_message()
    }
}

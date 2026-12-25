//! The server returns more than a preferences form, including private keys
//! and migration markers. Only named settings with a known type are editable.
use super::{
    Access,
    Section::{self, *},
};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Switch,
    Bit,
    Text(usize),
    Paragraph(usize),
    Number(u32, u32, &'static str),
    Choice(&'static [&'static str]),
    Channel,
    Channels,
    Image,
}
use Kind::*;
pub(super) struct Field {
    pub page: Section,
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    pub hint: &'static str,
}
macro_rules! fields {
    ($($page:ident { $( $key:ident, $name:literal, $shape:expr, $default:literal $(, $hint:literal)? ; )* })*)=>{
        pub(super) const FIELDS:&[Field]=&[
            $($( Field{ page:$page, key:stringify!($key), label:$name, kind:$shape, default:$default, hint:concat!($($hint)?) }, )*)*
        ];
    }
}
fields! {
    Branding {
        server_name, "Server name", Text(32), "", "Clear to use the name configured by the host.";
        server_title, "Window title", Text(40), "";
        server_icon, "Server icon", Image, "";
        server_banner, "Server banner", Image, "";
        banner_default_height, "Banner height", Number(80,400,"px"),"140";
        banner_default_offset, "Banner position", Number(0,100,"%"),"50";
        welcome_message, "Welcome message", Paragraph(500),"";
        welcome_attach_avatar, "Show the avatar in welcome messages", Switch,"false";
        login_show_icon, "Show the icon on sign-in", Switch,"true";
        login_show_banner, "Show the banner on sign-in", Switch,"true";
        login_message, "Sign-in message", Paragraph(500),"";
        default_locale, "Default language", Choice(&["","en","fr","de","es","pl","ru","uk","zh","pt","fa","ja","ko"]),"";
        default_theme, "Default Haven theme", Choice(&["","haven","discord","matrix","tron","halo","lotr","cyberpunk","nord","dracula","bloodborne","darksouls","eldenring","ice","abyss","minecraft","ffx","zelda","fallout","scripture","chapel","gospel","midnightpurple","crt","win95","rgb","daylight","cloudy","lemonade","strawberry"]),"","Members can still choose a personal theme.";
    }
    Community {
        member_visibility, "Member list", Choice(&["all","online","none"]), "all";
        member_list_needs_permission, "Require View Channel Members", Switch,"false","Also limits mentions and starting new direct messages.";
        category_layout, "Channel categories", Choice(&["list","tabs"]),"list";
        channel_sort_mode, "Channel order", Choice(&["manual","alpha","created","oldest","dynamic"]),"manual";
        channel_cat_sort, "Category order", Choice(&["manual","az","za"]),"manual";
        hide_disabled_channel_badges, "Hide disabled feature badges", Switch,"false";
        media_group_layout, "Multiple photos", Choice(&["grid","stacked"]),"grid";
        role_icon_sidebar, "Show role icons in the sidebar", Switch,"true";
        role_icon_chat, "Show role icons in chat", Switch,"false";
        role_icon_after_name, "Put the role icon after the name", Switch,"false";
        max_message_chars, "Message length", Number(200,100000,"characters"),"2000";
        max_poll_options, "Options per poll", Number(2,25,"options"),"10";
        allow_self_purge, "Let members delete all their own messages", Switch,"false";
        default_join_channels, "Join on registration", Channels,"","Choose which public channels new members join.";
        max_invite_uses, "Maximum uses per delegated invite", Number(0,100000,"uses"),"0","Zero allows unlimited uses.";
        vanity_code, "Custom invite code", Text(32),"","3 to 32 letters, numbers, underscores or dashes. Clear to remove.";
    }
    Registration {
        guests_enabled, "Allow guests", Switch,"false";
        guest_channels, "Channels available to guests", Channels,"";
        guests_allow_voice, "Let guests join voice", Switch,"true";
        registration_token_enabled, "Require a registration token", Switch,"false","Set up a token before requiring it.";
        invites_bypass_registration_token, "Allow invites without a token", Switch,"false";
        registration_rate_limit_enabled, "Limit new registrations", Switch,"false";
        registration_rate_limit_per_hour, "Registrations per hour", Number(1,100000,"accounts"),"20";
        registration_captcha_enabled, "Check registrations with Turnstile", Switch,"false","Requires a site key and secret configured on the server.";
        turnstile_site_key, "Turnstile site key", Text(200),"";
        session_duration_days, "Session lifetime", Number(0,365,"days"),"0","Zero keeps sessions signed in until revoked.";
        admin_password_reset_enabled, "Allow admin password resets", Switch,"false";
        referrer_policy, "Referrer policy", Choice(&["no-referrer","origin","origin-when-cross-origin","same-origin","strict-origin","strict-origin-when-cross-origin"]),"no-referrer";
        custom_tos, "Custom terms", Paragraph(50000),"";
        oidc_enabled, "Enable single sign-on", Bit,"0","The provider secret must already be configured by the host.";
        oidc_issuer_url, "Issuer URL", Text(2048),"";
        oidc_client_id, "Client ID", Text(200),"";
        oidc_scopes, "OpenID scopes", Text(200),"openid profile email";
        oidc_create_users, "Create accounts on first sign-in", Bit,"0";
        oidc_button_label, "Sign-in button label", Text(40),"";
    }
    Automatic {
        automod_enabled,"Enable AutoMod",Switch,"true";
        automod_link_mode,"Link filtering",Choice(&["off","allowlist","blocklist"]),"allowlist";
        automod_link_min_account_hours,"Minimum account age for links",Number(0,8760,"hours"),"24";
        automod_new_account_post_minutes,"Wait before posting",Number(0,10080,"minutes"),"0";
        automod_link_exempt_level,"Exempt role level",Number(0,100,"and above"),"50";
        automod_scan_edits,"Check edited messages",Switch,"true";
        automod_scan_profile,"Check member profiles",Switch,"true";
        automod_scan_dms,"Check direct messages",Switch,"true","Encrypted content cannot be read by the server.";
        automod_block_ip_urls,"Block IP address links",Switch,"true";
        automod_block_punycode,"Block Punycode domains",Switch,"true";
        automod_block_obfuscated,"Block disguised links",Switch,"true";
        automod_preview_allowlist_only,"Limit link previews to approved domains",Switch,"true";
        automod_ai_enabled,"Use experimental AI link checks",Switch,"false";
        automod_ban_ip,"Include the IP address in AutoMod bans",Switch,"false";
    }
    Uploads {
        max_upload_mb,"File size",Number(1,102400,"MB"),"25","The native client accepts up to 32 MB per attachment.";
        max_attachments,"Attachments per message",Number(1,50,"files"),"10";
        max_avatar_mb,"Avatar size",Number(1,10,"MB"),"2";
        max_banner_mb,"Banner size",Number(1,20,"MB"),"5";
        max_emoji_kb,"Custom emoji size",Number(64,1024,"KB"),"256";
        max_sticker_kb,"Sticker size",Number(256,10240,"KB"),"1024";
        max_sound_kb,"Soundboard clip size",Number(256,10240,"KB"),"1024";
        max_tags_per_attachment,"Tags per attachment",Number(1,20,"tags"),"3";
        max_tag_len,"Tag length",Number(1,50,"characters"),"20";
        blocked_upload_extensions,"Blocked file types",Text(1500),"","Enter comma-separated file extensions without dots.";
        preferred_gif_search,"GIF search provider",Choice(&["","klipy","giphy","tenor"]),"","Uses the providers configured on Haven.";
        unicode_emoji_auto_update,"Refresh built-in emoji monthly",Switch,"false";
    }
    Storage {
        auto_backup_enabled,"Automatic backups",Switch,"false";
        auto_backup_interval_hours,"Back up every",Choice(&["6","12","24","168","720"]),"24";
        auto_backup_retention,"Backups to keep",Number(1,50,"backups"),"7";
        cleanup_enabled,"Automatic file cleanup",Switch,"false","Files removed by scheduled cleanup may be lost permanently.";
        cleanup_max_age_days,"Maximum file age",Number(0,3650,"days"),"0","Zero disables the age limit.";
        cleanup_max_size_mb,"Maximum file size",Number(0,100000,"MB"),"0","Zero disables the individual size limit.";
        cleanup_max_uploads_mb,"Upload storage budget",Number(0,10000000,"MB"),"0","Zero disables the total limit.";
        deleted_retention_days,"Keep deleted files for",Number(1,3650,"days"),"7";
        keep_self_destructed_attachments,"Retain files from disappearing messages",Switch,"true","When off, unreferenced files may be permanently removed at expiry.";
    }
    Network {
        media_proxy_enabled,"Proxy remote images",Switch,"true";
        fcm_enabled,"Mobile push notifications",Switch,"true";
        fcm_hide_content,"Hide content in mobile notifications",Switch,"true";
        voice_ice_disabled,"Disable external voice discovery",Switch,"false";
        stun_urls,"STUN servers",Paragraph(4200),"","Enter one stun: or stuns: address per line.";
        turn_url,"TURN server",Text(200),"","Use a turn: or turns: address. Clearing it restores the host setting.";
        turn_username,"TURN username",Text(200),"";
        voice_force_relay,"Require TURN for calls",Switch,"false","Requires a working TURN server.";
        voice_relay_mode,"Large server relay",Choice(&["off","builtin"]),"off","Changing the relay restarts it and may interrupt calls or open server ports. Right-click Join voice to use it for one call.";
        voice_relay_port,"Relay port",Number(1024,65527,""),"40000";
        voice_relay_workers,"Relay workers",Number(1,8,"workers"),"1";
        voice_relay_address,"Relay address",Text(253),"";
    }
    Logging {
        message_log_days,"Keep edited and deleted messages",Number(0,90,"days"),"0","Zero disables message logging for moderators.";
        audit_events_channel,"Publish audit events in",Channel,"","Select a private staff channel. Everyone in that channel can see these events.";
        auto_away_enabled,"Set inactive members away",Switch,"true";
        auto_away_visible_minutes,"While Haven is visible",Number(1,60,"minutes"),"5";
        auto_away_hidden_minutes,"In the background",Number(1,60,"minutes"),"2";
        update_banner_admin_only,"Only notify admins of server updates",Switch,"false";
        update_channel_early,"Include early server releases",Switch,"false";
    }
    Allowlist {
        whitelist_enabled,"Limit registration to approved usernames",Switch,"false";
    }
}

impl Field {
    pub fn allowed(&self, rights: &Access) -> bool {
        if !rights.permits(self.page) {
            return false;
        }
        match self.key {
            "server_icon" | "server_banner" => rights.owner,
            "automod_ban_ip" => rights.has("ban_ip"),
            _ => true,
        }
    }
    pub fn matches(&self, query: &str) -> bool {
        self.label.to_lowercase().contains(query)
            || self.key.replace('_', " ").contains(query)
            || self.hint.to_lowercase().contains(query)
    }
    pub fn validate(&self, raw: &str, access: &Access) -> Result<String, String> {
        let value = raw.trim();
        if !self.allowed(access) {
            return Err("Your permissions changed. Reopen server settings.".into());
        }
        let invalid = |hint: &str| Err(format!("{} · {hint}", self.label));
        let n = value.encode_utf16().count();
        match self.kind {
            Switch if !["true", "false"].contains(&value) => {
                return invalid("Use the on or off switch.")
            }
            Bit if !["1", "0"].contains(&value) => return invalid("Use the on or off switch."),
            Number(min, max, _) => {
                let max = if self.key == "automod_link_exempt_level" {
                    max.min(access.level as u32)
                } else {
                    max
                };
                if !value
                    .parse::<u32>()
                    .is_ok_and(|v| (min..=max).contains(&v) && v.to_string() == value)
                {
                    return invalid(&format!("Use a whole number from {min} to {max}."));
                }
            }
            Paragraph(limit) | Text(limit) if n > limit => {
                return invalid(&format!("Use up to {limit} characters."))
            }
            Choice(options) if !options.contains(&value) => {
                return invalid("Pick an option from the list.")
            }
            Channel
                if !value.is_empty()
                    && (n != 8 || !value.bytes().all(|c| c.is_ascii_hexdigit())) =>
            {
                return invalid("Select a channel.")
            }
            Channels
                if !value.is_empty()
                    && !channel_ids(self.key, value)
                        .is_some_and(|v| v.len() <= 500 && v.iter().all(|i| *i > 0)) =>
            {
                return invalid("Select up to 500 channels.")
            }
            Image if !value.is_empty() => return invalid("Choose an image from your computer."),
            _ => {}
        }
        let uri = |text: &str, protocol: &str| {
            let Some((scheme, endpoint)) = text.split_once(':') else {
                return false;
            };
            (scheme.eq_ignore_ascii_case(protocol)
                || scheme.eq_ignore_ascii_case(&format!("{protocol}s")))
                && !endpoint.is_empty()
                && text.len() <= 200
                && !text.contains(char::is_whitespace)
        };
        match self.key {
            "vanity_code"
                if n > 0
                    && (n < 3
                        || !value
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))) =>
            {
                return invalid("Use 3–32 letters, numbers, dashes or underscores.")
            }
            "blocked_upload_extensions" => {
                let mut types = Vec::new();
                for raw in value.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
                    let x = raw
                        .trim_start_matches("*.")
                        .trim_start_matches('.')
                        .to_ascii_lowercase();
                    if x.is_empty() {
                        continue;
                    }
                    if x.len() > 15 || !x.bytes().all(|b| b.is_ascii_alphanumeric()) {
                        return invalid("Use file extensions of up to 15 letters or numbers.");
                    }
                    if !types.contains(&x) {
                        types.push(x);
                    }
                }
                if types.len() > 100 {
                    return invalid("Use up to 100 file types.");
                }
                return Ok(types.join(","));
            }
            "stun_urls" if !value.is_empty() => {
                let list: Vec<_> = value
                    .split([',', '\n'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if list.len() > 20 || list.iter().any(|s| !uri(s, "stun")) {
                    return invalid("Use up to 20 stun: or stuns: addresses.");
                }
            }
            "turn_url" if n > 0 && !uri(value, "turn") => {
                return invalid("Use a turn: or turns: address.")
            }
            "oidc_issuer_url"
                if n > 0
                    && !url::Url::parse(value).is_ok_and(|u| {
                        u.scheme() == "https"
                            && u.host().is_some()
                            && u.password().is_none()
                            && u.username().is_empty()
                    }) =>
            {
                return invalid("Use an HTTPS provider URL without credentials.")
            }
            "oidc_scopes"
                if !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_ :.-/".contains(&b)) =>
            {
                return invalid("Check your provider scopes.")
            }
            "voice_relay_address"
                if !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".:-".contains(&b)) =>
            {
                return invalid("Use a host name or IP address.")
            }
            _ => {}
        }
        Ok(value.to_owned())
    }
}

pub fn channel_ids(key: &str, value: &str) -> Option<Vec<i64>> {
    if value.is_empty() {
        return Some(vec![]);
    }
    if key == "guest_channels" {
        value.split(',').map(|v| v.trim().parse().ok()).collect()
    } else {
        serde_json::from_str(value).ok()
    }
}
pub fn get(key: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn every_key_is_unique_and_defaults_pass_validation() {
        let admin = Access::from_session(&json!({"id":1,"isAdmin":true}));
        let mut keys = std::collections::HashSet::new();
        for f in FIELDS {
            assert!(keys.insert(f.key));
            assert_eq!(f.validate(f.default, &admin).unwrap(), f.default);
            assert!(![
                "turn_password",
                "giphy_api_key",
                "registration_token",
                "server_code",
                "turnstile_secret_key"
            ]
            .contains(&f.key));
        }
    }
    #[test]
    fn delegated_managers_cannot_change_privileged_fields_or_raise_their_own_ceiling() {
        let manager = Access::from_session(
            &json!({"id":9,"effectiveLevel":42,"globalPermissions":["manage_server"]}),
        );
        for (key, value) in [
            ("max_poll_options", "26"),
            ("server_icon", ""),
            ("message_log_days", "1"),
            ("automod_link_exempt_level", "43"),
            ("server_name", &"🌊".repeat(17)),
        ] {
            assert!(get(key).unwrap().validate(value, &manager).is_err());
        }
        assert_eq!(
            get("blocked_upload_extensions")
                .unwrap()
                .validate("EXE, .bat; exe", &manager)
                .unwrap(),
            "exe,bat"
        );
    }
}

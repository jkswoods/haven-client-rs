//! Presets are local, editable starting points. Never send an assignment or
//! auto-assign a role from the template picker.
use super::*;

const MEMBER: &[&str] = &[
    "edit_own_messages",
    "delete_own_messages",
    "send_self_destruct",
    "upload_files",
    "use_voice",
    "use_tts",
    "view_history",
    "view_channel_members",
];

struct Template {
    name: &'static str,
    level: i64,
    color: &'static str,
    hint: &'static str,
    extra: &'static [&'static str],
    upload: Option<i64>,
}

const PRESETS: &[Template] = &[
    Template {
        name: "Member",
        level: 1,
        color: "#95a5a6",
        hint: "Post, upload, see history and use voice",
        extra: &[],
        upload: None,
    },
    Template {
        name: "Media poster",
        level: 5,
        color: "#e67e22",
        hint: "Member access with a 100 MB server upload limit",
        extra: &[],
        upload: Some(100),
    },
    Template {
        name: "Trusted",
        level: 10,
        color: "#f1c40f",
        hint: "Invite people and manage temporary rooms and the queue",
        extra: &["create_temp_channel", "invite_users", "manage_music_queue"],
        upload: None,
    },
    Template {
        name: "Event host",
        level: 20,
        color: "#9b59b6",
        hint: "Set topics, mention everyone and manage sounds",
        extra: &[
            "create_temp_channel",
            "set_channel_topic",
            "mention_everyone",
            "manage_music_queue",
            "manage_soundboard",
        ],
        upload: None,
    },
    Template {
        name: "Helper",
        level: 30,
        color: "#2ecc71",
        hint: "Pin messages, mute people and moderate lower ranks",
        extra: &[
            "delete_lower_messages",
            "pin_message",
            "mute_user",
            "set_channel_topic",
            "create_temp_channel",
            "invite_users",
            "manage_music_queue",
        ],
        upload: None,
    },
    Template {
        name: "Moderator",
        level: 50,
        color: "#3498db",
        hint: "Manage channels, moderate members and promote lower ranks",
        extra: &[
            "delete_message",
            "delete_lower_messages",
            "pin_message",
            "archive_messages",
            "kick_user",
            "mute_user",
            "ban_user",
            "rename_channel",
            "rename_sub_channel",
            "set_channel_topic",
            "manage_sub_channels",
            "manage_channel_settings",
            "create_channel",
            "create_temp_channel",
            "invite_users",
            "mention_everyone",
            "view_all_members",
            "manage_music_queue",
            "promote_user",
            "read_only_override",
            "view_audit_log",
        ],
        upload: None,
    },
];

impl Template {
    fn draft(&self, a: &Access) -> Option<Edit> {
        if !a.permits(Section::Roles)
            || self.level >= a.level
            || (self.upload.is_some() && !a.owner)
            || !MEMBER.iter().chain(self.extra).all(|key| grantable(a, key))
        {
            return None;
        }
        Some(Edit {
            name: self.name.into(),
            level: self.level,
            color: self.color.into(),
            grants: MEMBER
                .iter()
                .chain(self.extra)
                .map(|&k| k.to_owned())
                .collect(),
            upload: self.upload,
            channel: false,
            id: None,
        })
    }
}

pub(super) fn picker(ui: &mut eg::Ui, p: Palette, a: &Access) -> Option<Mode> {
    ui.heading("New role");
    ui.colored_label(
        p.muted,
        "Start from scratch or review a preset before saving.",
    );
    let mut selected = None;
    let empty = Edit::new(&Value::Null, a);
    if w::hand(ui.button("Blank role")).clicked() {
        selected = Some(Mode::Edit(empty.clone(), empty.clone()));
    }
    for template in PRESETS {
        let Some(draft) = template.draft(a) else {
            continue;
        };
        ui.add_space(4.);
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if w::hand(ui.button(template.name)).clicked() {
                    selected = Some(Mode::Edit(empty.clone(), draft.clone()));
                }
                ui.label(format!(
                    "Level {} · {} permissions",
                    draft.level,
                    draft.grants.len()
                ));
            });
            ui.colored_label(p.secondary, template.hint);
        });
    }
    selected
}

#[test]
fn role_presets_only_offer_complete_delegable_grants() {
    let mut a = Access::from_session(&json!({"id":2,"isAdmin":true}));
    let blank = Edit::new(&Value::Null, &a);
    for t in PRESETS {
        let draft = t.draft(&a).unwrap();
        let body = draft.action(&a, &blank).unwrap().body;
        assert_eq!(body["level"], t.level);
        assert_eq!(
            body["permissions"].as_array().unwrap().len(),
            MEMBER.len() + t.extra.len()
        );
        assert_eq!(body["maxUploadMb"].as_i64(), t.upload);
        assert!(draft
            .grants
            .iter()
            .all(|key| GROUPS.iter().any(|(_, keys)| keys.contains(&key.as_str()))));
        assert!(body.get("autoAssign").is_none());
    }
    a.apply(&json!({"isAdmin":false,"globalPermissions":["manage_roles","*"],"effectiveLevel":30}));
    assert_eq!(
        PRESETS
            .iter()
            .filter_map(|t| t.draft(&a))
            .map(|e| e.name)
            .collect::<Vec<_>>(),
        ["Member", "Trusted", "Event host"]
    );
    a.apply(&json!({"globalPermissions":["manage_roles"],"effectiveLevel":60}));
    assert!(PRESETS.iter().all(|t| t.draft(&a).is_none()));
}

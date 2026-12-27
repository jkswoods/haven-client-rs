//! Fictional accounts shared by the offline native gallery and the UI tests.
use super::*;
use serde_json::json;

pub(super) const A: &str = "https://orchard.example";
pub(super) const B: &str = "https://boathouse.example";

pub(super) fn room(id: i64, name: &str, unread: u64) -> Value {
    json!({"id":id,"code":format!("dm{id:06}"),"is_dm":1,"name":"DM","latestMessageId":id*20,
        "dm_target":{"id":id+100,"username":name,"avatarShape":"circle"},"unreadCount":unread})
}
fn session(host: &str, label: &str, contacts: &[(&str, u64)]) -> App {
    let channel = json!({"id":1,"code":"public01","name":"general","unreadCount":13});
    let mut app = App {
        host: host.into(),
        host_fixed: true,
        connected: true,
        user: "Maple".into(),
        identity: json!({"id":10,"username":"Maple","status":"online"}),
        active: channel.clone(),
        channels: vec![channel],
        ..Default::default()
    };
    app.nav.server = label.into();
    app.channels.extend(
        contacts
            .iter()
            .enumerate()
            .map(|(i, (name, count))| room(i as i64 + 2, name, *count)),
    );
    app
}

// Build without a selected bookmark so setup cannot trigger an extra sign-in.
pub(super) fn signed_in_desktop(
    badge: eg::TextureHandle,
    saved: Bookmarks,
    active: App,
) -> Desktop {
    let mut desktop = Desktop::with_bookmarks(badge, Bookmarks::default(), Default::default());
    desktop.prefs = Default::default();
    desktop.current.clone_from(&saved.current);
    desktop.saved = saved;
    desktop.active = active;
    desktop
}

pub(super) fn sample(ctx: &eg::Context, p: Palette) -> Desktop {
    let mut a = session(
        A,
        "Orchard Club",
        &[("Robin", 2), ("Cleo", 0), ("Rafi", 0), ("Sera", 0)],
    );
    let mut b = session(
        B,
        "The Boathouse",
        &[("Robin", 0), ("Ellis", 4), ("Niko", 0), ("Luna", 0)],
    );
    a.personal_event("preferences", &json!({"pinned_dms":"[\"dm000003\"]"}));
    a.nav.drafts.insert("dm000004".into(), "Local draft".into());
    a.channels[1]["dm_target"]["online"] = json!(true);
    a.channels[2]["dm_target"]["online"] = json!(true);
    a.channels[3]["dm_target"]["online"] = json!(false);
    b.channels[2]["dm_target"]["online"] = json!(true);
    b.channels[2]["dm_target"]["status"] = json!("away");
    b.channels[3]["dm_target"]["online"] = json!(false);
    a.addons.palette = p;
    b.addons.palette = p;
    let mut saved = Bookmarks::default();
    saved.put(A, &a.nav.server);
    saved.put(B, &b.nav.server);
    saved.current = A.into();
    let badge = ctx.load_texture(
        "Haven",
        crate::media::decode(include_bytes!("../../../assets/icon.png"), 128)
            .unwrap()
            .remove(0)
            .0,
        Default::default(),
    );
    let mut desktop = signed_in_desktop(badge, saved, a);
    desktop.parked.insert(B.into(), b);
    desktop.direct = Some(Directory {
        browse: true,
        ..Default::default()
    });
    desktop
}

#[cfg(feature = "preview-examples")]
impl Desktop {
    pub(crate) fn example_directs(ctx: &eg::Context, p: Palette) -> Self {
        let mut desktop = sample(ctx, p);
        desktop.direct = Some(Directory {
            browse: true,
            focus: true,
            query: "Robin".into(),
            ..Default::default()
        });
        desktop
    }

    pub(crate) fn draw_example_directs(&mut self, root: &mut eg::Ui, p: Palette) {
        self.apply_preferences(root.ctx());
        self.bar(root, p);
        self.rail(root, p);
        self.workspace(root, p);
    }
}

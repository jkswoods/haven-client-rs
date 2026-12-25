//! The server owns update discovery, verification, installation and rollback.
//! A fresh, explicitly reviewed opaque offer is the only thing we can apply.
use super::*;
use crate::protocol::api::{self, Change};
use std::sync::mpsc;
use zeroize::Zeroizing;

const CHECK: &str = "/api/admin/extensions/check";
const APPLY: &str = "/api/admin/extensions/apply";
#[derive(Default)]
pub(super) struct Maintenance {
    items: Vec<Extension>,
    until: Option<Instant>,
    work: Option<Worker>,
    notice: String,
    review: Option<(usize, usize)>,
    approved: bool,
}
struct Worker {
    applying: Option<String>,
    result: mpsc::Receiver<Result<Value, String>>,
    until: Instant,
}
struct Extension {
    file: String,
    kind: String,
    repo: String,
    version: String,
    warning: String,
    blocked: String,
    error: String,
    offers: Vec<Offer>,
}
struct Offer {
    version: String,
    rollback: bool,
    notes: String,
    token: Zeroizing<String>,
}
fn plain(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
fn parse(row: &Value) -> Option<Extension> {
    let file = s(row, "file");
    let kind = s(row, "type");
    if !matches!(kind, "plugin" | "theme") || !plain(file, 255) || file.contains(['/', '\\']) {
        return None;
    }
    let version = s(row, "version");
    let repo = s(row, "repo");
    let mut offers = vec![];
    if repo
        .split_once('/')
        .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains('/'))
        && plain(repo, 200)
        && plain(version, 80)
    {
        for v in field(row, "offers").iter().take(2) {
            let rollback = match s(v, "action") {
                "rollback" => true,
                "install" => false,
                _ => continue,
            };
            let token = s(v, "token");
            let dest = s(v, "version");
            if !plain(token, 128)
                || !token
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
                || !plain(dest, 80)
                || version == dest
            {
                continue;
            }
            offers.push(Offer {
                rollback,
                version: dest.into(),
                token: Zeroizing::new(token.into()),
                notes: preview(s(v, "notes"), 20000),
            });
        }
    }
    Some(Extension {
        file: file.into(),
        kind: kind.into(),
        repo: preview(repo, 200),
        version: preview(version, 80),
        warning: preview(s(row, "warning"), 400),
        blocked: preview(s(row, "blockedUpdate"), 400),
        error: preview(s(row, "error"), 400),
        offers,
    })
}
fn owner(app: &App) -> bool {
    app.can_admin() && app.access_rights.owner && !app.prefs.streamer && !app.token.is_empty()
}
impl Maintenance {
    pub fn dirty(&self) -> bool {
        self.review.is_some()
    }
    pub fn invalidate(&mut self) {
        self.until = None;
        self.review = None;
        self.approved = false;
        self.items.clear();
        if self.work.as_ref().is_none_or(|w| w.applying.is_none()) {
            self.work = None;
            self.notice = "The server’s extensions changed. Check again for current offers.".into();
        }
    }
    fn current(&self) -> Option<(&Extension, &Offer)> {
        let (i, j) = self.review?;
        let item = self.items.get(i)?;
        Some((item, item.offers.get(j)?))
    }
    fn job(&self, app: &App, apply: bool) -> Option<(&'static str, Value, Option<String>)> {
        if !owner(app) || self.work.is_some() {
            return None;
        }
        if !apply {
            return self.review.is_none().then(|| (CHECK, json!({}), None));
        }
        if !self.approved || self.until? <= Instant::now() {
            return None;
        }
        let (_, offer) = self.current()?;
        Some((
            APPLY,
            json!({"token":offer.token.as_str()}),
            Some(offer.version.clone()),
        ))
    }
    fn submit(&mut self, app: &App, ctx: &eg::Context, apply: bool) {
        let Some((path, body, applying)) = self.job(app, apply) else {
            return;
        };
        let (tx, result) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        let host = app.host.clone();
        let token = Zeroizing::new(app.token.clone());
        self.items.clear();
        self.review = None;
        self.approved = false;
        self.notice.clear();
        self.until = (!apply).then(|| Instant::now() + Duration::from_secs(9 * 60));
        self.work = Some(Worker {
            applying,
            result,
            until: Instant::now() + Duration::from_secs(95),
        });
        std::thread::spawn(move || {
            let answer = api::change(&host, &token, path, Change::Post(body));
            let _ = tx.send(answer);
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) {
        let Some(worker) = &self.work else { return };
        let result = match worker.result.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) if worker.until > Instant::now() => return,
            Err(_) => Err(UNCONFIRMED.into()),
        };
        self.notice = match result {
            Ok(data) if worker.applying.is_none() && data["extensions"].is_array() => {
                let rows = field(&data, "extensions");
                self.items = rows.iter().take(256).filter_map(parse).collect();
                if rows.is_empty() {
                    "Haven found no extensions with update metadata.".into()
                } else if self.items.len() != rows.len() {
                    "Some entries could not be displayed. Showing up to 256 extensions.".into()
                } else {
                    format!("Checked {} extensions.", self.items.len())
                }
            }
            Ok(data)
                if worker.applying.is_some()
                    && data["reloadRequired"] == true
                    && worker.applying.as_deref() == Some(s(&data, "version")) =>
            {
                format!("Haven installed {}. Reload affected clients to use it. Review local scripts separately.",s(&data,"version"))
            }
            Ok(_) => UNCONFIRMED.into(),
            Err(why) => why,
        };
        self.work = None;
    }
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        if !owner(app) {
            *self = Self::default();
            ui.label("Sign in as the server owner to check extensions.");
            return;
        }
        self.poll();
        if let Some(worker) = &self.work {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if worker.applying.is_some() {
                    "Waiting for Haven to apply the change…"
                } else {
                    "Checking installed plugins and themes…"
                });
            });
            ui.ctx()
                .request_repaint_after(worker.until.saturating_duration_since(Instant::now()));
            w::dialog::hint(ui,p,"Leaving this page closes the results. The server may finish the request in the background.");
            return;
        }
        if let Some(until) = self.until {
            if let Some(left) = until.checked_duration_since(Instant::now()) {
                ui.ctx().request_repaint_after(left);
            } else {
                self.invalidate();
                self.notice = "These offers expired. Check again to refresh them.".into();
            }
        }
        if let Some((item, offer)) = self.current() {
            let title = if offer.rollback {
                "Roll back"
            } else {
                "Update"
            };
            ui.label(bold(format!("{title} {}?", item.file), 17.));
            ui.label(format!(
                "{}  ·  {} → {}",
                item.repo, item.version, offer.version
            ));
            if !item.warning.is_empty() {
                ui.colored_label(p.danger, &item.warning);
            }
            w::dialog::group(ui, p, |ui| {
                ui.label(bold("Publisher notes", 14.));
                eg::ScrollArea::vertical().max_height(136.).show(ui, |ui| {
                    ui.label(if offer.rollback {
                        "Restore the version backed up on this server."
                    } else if offer.notes.is_empty() {
                        "No release notes supplied."
                    } else {
                        &offer.notes
                    });
                });
            });
            ui.label(if item.kind=="plugin"{"Plugin code can access client data. This changes what the server distributes to members."}else{"This changes the theme distributed to members on this server."});
            w::hand(ui.checkbox(&mut self.approved, "I trust this publisher and version"));
            ui.horizontal_wrapped(|ui| {
                if click(ui, "Back", true) {
                    self.review = None;
                    self.approved = false;
                }
                if click(ui, title, self.approved) {
                    self.submit(app, ui.ctx(), true);
                }
            });
            return;
        }
        w::dialog::hint(ui,p,"Ask Haven to check the plugins and themes it distributes. Local plugin approvals and the desktop updater stay separate.");
        if click(ui, "Check server extensions", true) {
            self.submit(app, ui.ctx(), false);
            return;
        }
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
        for (i, item) in self.items.iter().enumerate() {
            ui.push_id(i, |ui| {
                w::dialog::group(ui, p, |ui| {
                    ui.label(bold(&item.file, 15.));
                    ui.label(format!("{} · {} · {}", item.kind, item.repo, item.version));
                    if !item.warning.is_empty() {
                        ui.colored_label(p.danger, &item.warning);
                    }
                    if !item.blocked.is_empty() {
                        ui.colored_label(p.danger, format!("Blocked update · {}", item.blocked));
                    }
                    if !item.error.is_empty() {
                        ui.label(&item.error);
                    }
                    if item.offers.is_empty() && item.error.is_empty() && item.blocked.is_empty() {
                        ui.label("No change offered.");
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (j, offer) in item.offers.iter().enumerate() {
                            let action = if offer.rollback {
                                "Review rollback"
                            } else {
                                "Review update"
                            };
                            if click(ui, &format!("{action} · {}", offer.version), true) {
                                self.review = Some((i, j));
                                self.approved = false;
                            }
                        }
                    });
                })
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rollback_and_install_forward_only_reviewed_tokens_until_expiry() {
        let (mut app, _) = super::super::tests::owner();
        app.token = "fixture".into();
        let row = json!({"type":"plugin","file":"sample.js","repo":"example/demo","version":"1.1.0","offers":[
            {"action":"install","token":"next-demo","version":"1.2.0","releaseUrl":"https://example.invalid"},
            {"action":"rollback","token":"back-demo","version":"1.0.0"}]});
        let mut view = Maintenance {
            items: vec![parse(&row).unwrap()],
            until: Some(Instant::now() + Duration::from_secs(20)),
            ..Default::default()
        };
        assert_eq!(view.job(&app, false).unwrap().0, CHECK);
        view.review = Some((0, 0));
        assert!(view.job(&app, true).is_none());
        view.approved = true;
        assert_eq!(
            view.job(&app, true).unwrap().1,
            json!({"token":"next-demo"})
        );
        view.review = Some((0, 1));
        assert_eq!(
            view.job(&app, true).unwrap().1,
            json!({"token":"back-demo"})
        );
        app.prefs.streamer = true;
        assert!(view.job(&app, true).is_none());
        app.prefs.streamer = false;
        view.until = Some(Instant::now());
        assert!(view.job(&app, true).is_none());
        view.invalidate();
        assert!(!view.dirty() && view.items.is_empty());
        app.access_rights =
            Access::from_session(&json!({"id":42,"globalPermissions":["manage_server"]}));
        assert!(view.job(&app, false).is_none());
    }

    #[test]
    #[ignore = "requires dev.py fixture admin and its isolated theme updater"]
    fn extension_maintenance_round_trip() {
        use crate::loopback::{feature_room, until};
        for flag in ["HAVEN_TEST_EPHEMERAL_SERVER", "HAVEN_TEST_THEME_FIXTURE"] {
            assert_eq!(std::env::var(flag).as_deref(), Ok("1"));
        }
        let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
        let member = feature_room("HAVEN_TEST_SECOND", "clubhouse");
        let ctx = eg::Context::default();
        let mut view = Maintenance::default();
        assert!(view.job(&member, false).is_none());
        let run = |app: &mut App, view: &mut Maintenance, apply| {
            view.submit(app, &ctx, apply);
            assert!(view.work.is_some());
            until(app, "theme fixture", |_| {
                view.poll();
                view.work.is_none()
            });
        };
        for (from, to, rollback) in [("1.0.0", "1.1.0", false), ("1.1.0", "1.0.0", true)] {
            run(&mut app, &mut view, false);
            assert_eq!(view.items.len(), 1, "{}", view.notice);
            let item = &view.items[0];
            assert_eq!(item.kind, "theme");
            assert_eq!(item.file, "Lake.theme.css");
            assert_eq!(item.repo, "example/room-colours");
            assert_eq!(item.version, from);
            assert!(item.blocked.contains("1.2.0") && item.blocked.contains("Withheld"));
            assert_eq!(item.offers.len(), 1);
            assert_eq!(item.offers[0].version, to);
            assert_eq!(item.offers[0].rollback, rollback);
            view.review = Some((0, 0));
            assert!(view.job(&app, true).is_none());
            view.approved = true;
            assert!(view.job(&member, true).is_none());
            run(&mut app, &mut view, true);
            assert!(
                view.notice.contains(&format!("installed {to}.")),
                "{}",
                view.notice
            );
            assert!(view.items.is_empty() && !view.dirty());
        }
        run(&mut app, &mut view, false);
        assert_eq!(view.items[0].version, "1.0.0");
    }
}

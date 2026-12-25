//! One local process per desktop, independent of server sessions. Discovery
//! and launch are separate foreground actions. No automatic start or restart.
mod process;
use super::*;
use process::Installation;
use std::sync::mpsc;

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Starting,
    Ready,
    Unverified,
    Slow,
    Stopping,
}
enum Event {
    Located(Result<Installation, &'static str>),
    State(Status),
    Exit(Result<(), &'static str>),
}
pub(super) struct Host {
    install: Option<Installation>,
    port: u16,
    status: Option<Status>,
    updates: Option<mpsc::Receiver<Event>>,
    stop: Option<mpsc::Sender<()>>,
    note: String,
    approved: bool,
    stopping: bool,
}
impl Default for Host {
    fn default() -> Self {
        Self {
            install: None,
            port: 3000,
            status: None,
            updates: None,
            stop: None,
            note: String::new(),
            approved: false,
            stopping: false,
        }
    }
}
impl Host {
    fn find(&mut self, ctx: &eg::Context, path: Option<std::path::PathBuf>) {
        if self.updates.is_some() {
            return;
        }
        self.note.clear();
        self.approved = false;
        self.install = None;
        let (tx, rx) = mpsc::channel();
        self.updates = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Event::Located(process::find(path)));
            ctx.request_repaint();
        });
    }
    fn start(&mut self, ctx: &eg::Context) {
        if !self.approved || self.updates.is_some() || self.status.is_some() || self.port < 1024 {
            return;
        }
        let Some(install) = self.install.clone() else {
            return;
        };
        self.approved = false;
        let (stop, control) = mpsc::channel();
        self.stop = Some(stop);
        let (tx, rx) = mpsc::channel();
        self.updates = Some(rx);
        self.status = Some(Status::Starting);
        self.note.clear();
        self.stopping = false;
        let ctx = ctx.clone();
        let port = self.port;
        std::thread::spawn(move || {
            let result = process::run(install, port, control, |status| {
                let _ = tx.send(Event::State(status));
                ctx.request_repaint();
            });
            let _ = tx.send(Event::Exit(result));
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) {
        while let Some(rx) = &self.updates {
            match rx.try_recv() {
                Ok(Event::Located(result)) => {
                    match result {
                        Ok(v) => self.install = Some(v),
                        Err(e) => self.note = e.into(),
                    }
                    self.updates = None;
                }
                Ok(Event::State(v)) => {
                    if self.status != Some(Status::Stopping) {
                        self.status = Some(v);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                result => {
                    self.note = match result {
                        Ok(Event::Exit(Ok(()))) => "Local server stopped.",
                        Ok(Event::Exit(Err(e))) => e,
                        _ => "Server status unavailable. Check the process before starting again.",
                    }
                    .into();
                    self.status = None;
                    self.updates = None;
                    self.stop = None;
                    self.stopping = false;
                }
            }
        }
    }
    pub(super) fn hide(&mut self) {
        self.approved = false;
        self.stopping = false;
    }
    pub(super) fn address(&mut self) -> Option<String> {
        self.poll();
        (self.status == Some(Status::Ready) && !self.stopping)
            .then(|| format!("http://127.0.0.1:{}", self.port))
    }
    pub(super) fn page(&mut self, ui: &mut eg::Ui, p: Palette, sharing: bool) -> bool {
        let mut connect = false;
        self.poll();
        if sharing {
            self.hide();
            w::dialog::hint(
                ui,
                p,
                "Stop sharing your screen to see local installation details.",
            );
            return false;
        }
        if let Some(state) = self.status {
            let url = format!("http://127.0.0.1:{}", self.port);
            w::dialog::group(ui, p, |ui| {
                ui.label(bold(
                    match state {
                        Status::Starting => "Starting the server…",
                        Status::Stopping => "Stopping the server…",
                        Status::Ready => "Local server running",
                        Status::Unverified => "Port open · check the address",
                        Status::Slow => "Process running · port not ready",
                    },
                    16.,
                ));
                if state == Status::Ready {
                    ui.label(&url);
                    if !self.stopping {
                        ui.horizontal_wrapped(|ui| {
                            connect = w::hand(ui.button("Connect to server…")).clicked();
                            if w::hand(ui.button("Copy local address")).clicked() {
                                ui.ctx().copy_text(url);
                            }
                        });
                    }
                } else if state == Status::Unverified {
                    w::dialog::hint(ui,p,"Haven didn’t respond over HTTP. Check the server configuration. For TLS, use Add server with the configured HTTPS address.");
                }
                w::dialog::hint(
                    ui,
                    p,
                    "The server stays open in the tray. Quitting Haven Native stops it.",
                );
                if state != Status::Stopping {
                    if self.stopping {
                        ui.label("Stopping disconnects anyone using this local server.");
                        ui.horizontal_wrapped(|ui| {
                            if w::hand(ui.button("Cancel")).clicked() {
                                self.stopping = false;
                            }
                            if w::hand(ui.button("Confirm stop")).clicked() {
                                if let Some(stop) = self.stop.take() {
                                    let _ = stop.send(());
                                }
                                self.status = Some(Status::Stopping);
                                self.stopping = false;
                            }
                        });
                    } else if w::hand(ui.button("Stop server…")).clicked() {
                        self.stopping = true;
                    }
                }
            });
            return connect;
        }
        if self.updates.is_some() {
            ui.spinner();
            ui.label("Checking the installation…");
            return false;
        }
        w::dialog::hint(ui,p,"Start a configured Haven server on this computer using an installed copy of Node.js. The client requests a loopback address.");
        if !self.note.is_empty() {
            ui.label(&self.note);
        }
        ui.horizontal_wrapped(|ui| {
            if w::hand(ui.button("Find installed server")).clicked() {
                self.find(ui.ctx(), None);
            }
            if w::hand(ui.button("Choose folder…")).clicked() {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    self.find(ui.ctx(), Some(path));
                }
            }
        });
        if let Some(info) = &self.install {
            w::dialog::group(ui, p, |ui| {
                ui.label(bold(format!("Haven {}", info.version), 16.));
                ui.label(info.dir.display().to_string());
                ui.label(R::new(format!("Node.js · {}", info.node.display())).color(p.secondary));
                ui.horizontal_wrapped(|ui| {
                    ui.label("Local port");
                    if ui
                        .add(eg::DragValue::new(&mut self.port).range(1024..=65535))
                        .changed()
                    {
                        self.approved = false;
                    }
                });
                ui.label("This runs server.js and its dependencies with your account’s access. Only run a trusted installation. Server settings can enable additional network services.");
                w::hand(ui.checkbox(
                    &mut self.approved,
                    "I trust this installation and its configuration",
                ));
            });
            if w::hand(ui.add_enabled(self.approved, eg::Button::new("Start local server")))
                .clicked()
            {
                self.start(ui.ctx());
            }
            if w::hand(ui.button("Forget folder")).clicked() {
                self.install = None;
                self.approved = false;
            }
        }
        false
    }
}

#[test]
fn local_connection_needs_a_ready_server_and_hides_during_capture() {
    use crate::widgets::dialog::harness::Dialog;
    for size in [eg::vec2(520., 480.), eg::vec2(1100., 790.)] {
        let host = Host {
            port: 3060,
            status: Some(Status::Unverified),
            ..Default::default()
        };
        let mut view = Dialog::new((host, false, false), size, |item, ctx, p| {
            eg::Modal::new("host-dialog".into()).show(ctx, |ui| {
                ui.set_width(366.);
                item.2 |= item.0.page(ui, p, item.1);
            });
        });
        assert!(view.item.0.address().is_none());
        assert!(!view.visible("Connect to server…"));
        view.item.0.status = Some(Status::Ready);
        view.item.1 = true;
        assert!(!view.visible("Connect to server…") && !view.visible("http://127.0.0.1:3060"));
        view.item.1 = false;
        view.click("Connect to server…");
        assert!(view.item.2);
        assert_eq!(
            view.item.0.address().as_deref(),
            Some("http://127.0.0.1:3060")
        );
        view.click("Stop server…");
        assert!(view.item.0.address().is_none() && view.visible("Confirm stop"));
        view.click("Cancel");
        assert!(view.item.0.address().is_some());
    }
}

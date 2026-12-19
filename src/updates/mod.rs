mod install;
mod release;

use crate::{
    configuration, eg, icons as i,
    theme::{bold, Palette},
    widgets as w, R,
};
use release::{Package, Update};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
struct Policy {
    automatic: bool,
    download: bool,
    preview: bool,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            automatic: true,
            download: true,
            preview: VERSION.contains('-'),
        }
    }
}
enum ResultEvent {
    Checked(Option<Update>),
    Downloaded(Arc<Package>),
    Installed,
}
enum State {
    Idle,
    Checking,
    Current,
    Available(Update),
    Downloading(Update),
    Ready(Arc<Package>),
    Installing,
    Failed(String),
}
type Reply = std::result::Result<ResultEvent, String>;
pub struct Updater {
    policy: Policy,
    state: State,
    progress: Arc<AtomicU64>,
    rx: Option<mpsc::Receiver<Reply>>,
    pub open: bool,
    confirm: bool,
    next: Instant,
    prefs_error: bool,
}
impl Default for Updater {
    fn default() -> Self {
        let policy = fs::read(configuration().join("updates.json"))
            .ok()
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default();
        Self {
            policy,
            state: State::Idle,
            progress: Arc::default(),
            rx: None,
            open: false,
            confirm: false,
            next: Instant::now() + Duration::from_secs(4),
            prefs_error: false,
        }
    }
}
impl Updater {
    fn launch(&mut self, ctx: &eg::Context, work: impl FnOnce() -> Reply + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }
    fn check(&mut self, ctx: &eg::Context) {
        if self.rx.is_some() {
            return;
        }
        self.state = State::Checking;
        self.next = Instant::now() + Duration::from_secs(6 * 3600);
        self.confirm = false;
        let preview = self.policy.preview;
        self.launch(ctx, move || {
            release::check(preview).map(ResultEvent::Checked)
        })
    }
    fn download(&mut self, ctx: &eg::Context, asset: Update) {
        self.state = State::Downloading(asset.clone());
        self.progress.store(0, Relaxed);
        let progress = self.progress.clone();
        self.launch(ctx, move || {
            asset
                .download(&progress)
                .map(|data| ResultEvent::Downloaded(Arc::new(data)))
        })
    }
    fn install(&mut self, ctx: &eg::Context, package: Arc<Package>) {
        self.state = State::Installing;
        self.confirm = false;
        self.launch(ctx, move || {
            install::install(&package).map(|_| ResultEvent::Installed)
        })
    }
    pub fn pending(&self) -> bool {
        matches!(
            self.state,
            State::Available(_) | State::Ready(_) | State::Downloading(_)
        )
    }
    pub fn installing(&self) -> bool {
        matches!(self.state, State::Installing)
    }
    pub fn poll(&mut self, ctx: &eg::Context) {
        if let Some(rx) = &self.rx {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Disconnected) => Err("Update interrupted.".into()),
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(150));
                    return;
                }
            };
            self.rx = None;
            match result {
                Ok(ResultEvent::Checked(Some(asset))) if self.policy.download => {
                    self.download(ctx, asset)
                }
                Ok(ResultEvent::Checked(Some(asset))) => self.state = State::Available(asset),
                Ok(ResultEvent::Checked(None)) => self.state = State::Current,
                Ok(ResultEvent::Downloaded(package)) => self.state = State::Ready(package),
                Ok(ResultEvent::Installed) => {
                    self.state = State::Idle;
                    ctx.send_viewport_cmd(eg::ViewportCommand::Close);
                }
                Err(e) => {
                    self.state = State::Failed(e);
                    self.confirm = false;
                }
            }
        } else if self.policy.automatic && !self.pending() {
            if self.next <= Instant::now() {
                self.check(ctx)
            } else {
                ctx.request_repaint_after(self.next.saturating_duration_since(Instant::now()));
            }
        }
    }
    pub fn show(&mut self, ctx: &eg::Context, p: Palette, has_work: bool) {
        if !self.open && !self.installing() {
            return;
        }
        let mut close = false;
        let mut check = false;
        let mut download = None;
        let mut install = None;
        let before = self.policy;
        let response=eg::Modal::new("updates".into()).frame(w::panel(p)).show(ctx,|ui|{
            ui.set_width((ctx.screen_rect().width()-64.).clamp(295.,408.));
            ui.horizontal(|ui|{
                ui.label(bold("Updates",21.).color(p.text));
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{
                    if !self.installing(){close=w::tool(ui,p,i::X,"Close",false).clicked();}
                });
            });
            ui.label(R::new(format!("Haven Native  ·  {VERSION}")).color(p.muted).size(13.));
            ui.add_space(6.);
            w::dim(p).show(ui,|ui|{
                ui.set_width(ui.available_width());
                match &self.state{
                    State::Idle=>{ui.label("Check GitHub Releases for a newer version.");}
                    State::Checking=>{ui.horizontal(|ui|{ui.spinner();ui.label("Checking for updates…");});}
                    State::Current=>{ui.colored_label(p.success,"You’re up to date.");}
                    State::Failed(e)=>{ui.colored_label(p.danger,e);}
                    State::Available(asset)=>{
                        ui.label(bold(format!("Version {} is available",asset.version),15.));
                        if w::labeled(ui,p,i::DOWNLOAD,"Download update",true,ui.available_width(),37.).clicked(){download=Some(asset.clone())}
                    }
                    State::Downloading(asset)=>{
                        ui.label(format!("Downloading {}…",asset.version));
                        ui.add(eg::ProgressBar::new(self.progress.load(Relaxed) as f32/asset.size() as f32).fill(p.accent).show_percentage());
                    }
                    State::Ready(package)=>{
                        ui.label(bold(format!("{} verified and ready",package.update.version),15.).color(p.success));
                        ui.label("Haven will reopen your saved session after the restart.");
                        if has_work{ui.colored_label(p.danger,"Restarting will end voice calls and discard unsent drafts and pending transfers.");}
                        if self.confirm&&has_work{
                            if w::labeled(ui,p,i::ROTATE_CW,"Discard and restart",true,ui.available_width(),38.).clicked(){install=Some(package.clone())}
                            if ui.button("Cancel").clicked(){self.confirm=false}
                        }else if w::labeled(ui,p,i::ROTATE_CW,"Install and restart",true,ui.available_width(),38.).clicked(){
                            if has_work{self.confirm=true}else{install=Some(package.clone())}
                        }
                    }
                    State::Installing=>{ui.horizontal(|ui|{ui.spinner();ui.label("Installing and restarting…");});}
                }
            });
            ui.add_space(4.);
            ui.add_enabled_ui(self.rx.is_none(),|ui|{
                check=w::labeled(ui,p,i::REFRESH_CW,"Check for updates",!self.pending(),ui.available_width(),38.).clicked();
                ui.add_space(4.);ui.separator();
                w::hand(ui.checkbox(&mut self.policy.automatic,"Check automatically"));
                w::hand(ui.checkbox(&mut self.policy.download,"Download verified releases automatically"));
                w::hand(ui.checkbox(&mut self.policy.preview,"Include pre-releases"));
            });
            if self.prefs_error{ui.colored_label(p.danger,"Couldn’t save these settings.");}
            w::hand(ui.hyperlink_to("View releases on GitHub",release::REPO));
        });
        if before != self.policy {
            self.prefs_error = fs::create_dir_all(configuration())
                .and_then(|_| {
                    fs::write(
                        configuration().join("updates.json"),
                        serde_json::to_vec(&self.policy).unwrap(),
                    )
                })
                .is_err();
            if before.preview != self.policy.preview {
                self.state = State::Idle;
                check = true
            }
        }
        if let Some(package) = install {
            self.install(ctx, package)
        } else if let Some(asset) = download {
            self.download(ctx, asset)
        } else if check {
            self.check(ctx)
        }
        if (close || response.should_close()) && !self.installing() {
            self.open = false;
            self.confirm = false
        }
    }
}

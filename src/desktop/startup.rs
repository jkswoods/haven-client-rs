//! The OS registration is the only source of truth. No Haven account, token,
//! server address or session flags belong in a login item.
use crate::{eg, theme::Palette, widgets as w};

#[cfg(target_os = "linux")]
#[path = "startup/linux.rs"]
mod platform;
#[cfg(target_os = "windows")]
#[path = "startup/windows.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "startup/macos.rs"]
mod platform;

#[cfg(any(target_os = "windows", target_os = "linux"))]
const ARG: &str = "--start-at-login";
#[cfg(any(target_os = "windows", target_os = "linux"))]
const FOREIGN: &str =
    "Another login item uses this name. Check your system’s startup settings before trying again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Off,
    On,
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    OtherCopy,
    #[cfg(target_os = "macos")]
    NeedsApproval,
    #[cfg(target_os = "macos")]
    Unlisted,
}
type State = Result<Status, &'static str>;

#[derive(Default)]
pub(super) struct Startup {
    state: Option<State>,
    focused: bool,
    issue: Option<&'static str>,
}
impl Startup {
    pub(super) fn page(&mut self, ui: &mut eg::Ui, p: Palette) {
        #[cfg(feature = "preview-examples")]
        if crate::media::examples::STORAGE.get().is_some() {
            return self.show(ui, p, || Ok(Status::Off), |_| Ok(()));
        }
        self.show(ui, p, platform::read, platform::set);
    }

    fn show(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        read: impl Fn() -> State,
        write: impl Fn(bool) -> Result<(), &'static str>,
    ) {
        let focused = ui.input(|i| i.focused);
        // Refresh on return from system settings. Avoid filesystem/OS calls on
        // every paint and never re-enable something the user disabled elsewhere.
        if focused && !self.focused {
            self.state = None;
            self.issue = None;
        }
        self.focused = focused;
        let state = *self.state.get_or_insert_with(&read);
        let mut change = None;
        w::dialog::group(ui, p, |ui| {
            let mut enabled = state == Ok(Status::On);
            #[cfg(target_os = "macos")]
            let pending = state == Ok(Status::NeedsApproval);
            #[cfg(not(target_os = "macos"))]
            let pending = false;
            let toggle = ui.add_enabled_ui(state.is_ok() && !pending, |ui| {
                w::dialog::switch(ui, p, &mut enabled, "Start at login")
            });
            if toggle.inner.changed() {
                change = Some(enabled);
            }
            match state {
                Err(msg) => {
                    ui.colored_label(p.secondary, msg);
                    if w::hand(ui.button("Check again")).clicked() {
                        self.state = None;
                        ui.ctx().request_repaint();
                    }
                }
                #[cfg(target_os = "macos")]
                Ok(Status::Unlisted) => {
                    ui.colored_label(
                        p.secondary,
                        "Ask macOS to open Haven Native when you sign in.",
                    );
                }
                #[cfg(target_os = "macos")]
                Ok(Status::NeedsApproval) => {
                    ui.colored_label(
                        p.secondary,
                        "Allow Haven Native in Login Items to finish setup.",
                    );
                    ui.horizontal_wrapped(|ui| {
                        if w::hand(ui.button("Open Login Items")).clicked() {
                            platform::open_settings();
                        }
                        if w::hand(ui.button("Remove request")).clicked() {
                            change = Some(false);
                        }
                    });
                }
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                Ok(Status::OtherCopy) => {
                    ui.colored_label(p.secondary, "Another copy of Haven starts at login. Turn this on to use this copy instead.");
                    if w::hand(ui.button("Stop starting the other copy")).clicked() {
                        change = Some(false);
                    }
                }
                Ok(Status::On | Status::Off) => {
                    ui.colored_label(
                        p.secondary,
                        "Open Haven Native when you sign in to this computer.",
                    );
                    #[cfg(target_os = "windows")]
                    if enabled {
                        ui.colored_label(
                            p.muted,
                            "Windows can pause this in Settings → Apps → Startup.",
                        );
                    }
                }
            }
            if state.is_ok() {
                if let Some(issue) = self.issue {
                    ui.colored_label(p.danger, issue);
                    #[cfg(target_os = "macos")]
                    if !pending && w::hand(ui.button("Open Login Items")).clicked() {
                        platform::open_settings();
                    }
                }
            }
        });
        if let Some(enable) = change {
            self.issue = write(enable).err();
            let actual = read();
            self.state = Some(actual);
            let expected = if enable { Status::On } else { Status::Off };
            #[cfg(target_os = "macos")]
            let expected = match (enable, actual) {
                (true, Ok(Status::NeedsApproval)) => Status::NeedsApproval,
                (false, Ok(Status::Unlisted)) => Status::Unlisted,
                _ => expected,
            };
            if self.issue.is_none() && actual.is_ok_and(|status| status != expected) {
                self.issue =
                    Some("The login item didn’t change. Check your system’s startup settings.");
            }
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod platform {
    pub(super) fn read() -> super::State {
        Err("Start at login is unavailable on this system.")
    }
    pub(super) fn set(_: bool) -> Result<(), &'static str> {
        Err("Start at login is unavailable on this system.")
    }
}

#[cfg(feature = "preview-examples")]
pub(crate) fn example(ui: &mut eg::Ui, p: Palette) {
    // Screenshots must never read or change a real login registration.
    ui.label(crate::theme::bold("Startup & updates", 22.).color(p.text));
    ui.add_space(9.);
    Startup::default().show(ui, p, || Ok(Status::Off), |_| Ok(()));
    ui.add_space(12.);
    w::caption(ui, p, "Updates");
    crate::updates::Updater::default().page(ui, p, false);
}

#[cfg(test)]
mod tests;

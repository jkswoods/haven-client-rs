use super::*;
use std::cell::Cell;

// Click the real widget, with no access to the user's login items.
#[derive(Default)]
struct Fixture {
    ctx: eg::Context,
    options: Startup,
    current: Cell<Option<Status>>,
    reads: Cell<u32>,
    writes: Cell<u32>,
    deny: bool,
}
impl Fixture {
    fn new() -> Self {
        let f = Self::default();
        crate::theme::fonts(&f.ctx);
        Palette::default().apply(&f.ctx);
        f
    }
    fn paint(&mut self, focused: bool, events: Vec<eg::Event>) -> eg::FullOutput {
        self.ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(290., 400.),
                )),
                focused,
                events,
                ..Default::default()
            },
            |root| {
                eg::CentralPanel::default().show_inside(root, |ui| {
                    self.options.show(
                        ui,
                        Palette::default(),
                        || {
                            self.reads.set(self.reads.get() + 1);
                            self.current.get().ok_or("Unavailable")
                        },
                        |enable| {
                            self.writes.set(self.writes.get() + 1);
                            if self.deny {
                                return Err("Permission denied");
                            }
                            self.current
                                .set(Some(if enable { Status::On } else { Status::Off }));
                            Ok(())
                        },
                    );
                });
            },
        )
    }
    fn label(&mut self, text: &str) -> eg::Pos2 {
        self.paint(true, vec![])
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                eg::Shape::Text(t) if t.galley.text() == text => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {text}"))
    }
    fn click(&mut self, text: &str) {
        self.paint(true, vec![]);
        let pos = self.label(text);
        for pressed in [true, false] {
            self.paint(
                true,
                vec![
                    eg::Event::PointerMoved(pos),
                    eg::Event::PointerButton {
                        pos,
                        button: eg::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    }
}

#[test]
fn opening_is_read_only_and_only_explicit_clicks_write() {
    let mut f = Fixture::new();
    f.current.set(Some(Status::Off));
    for _ in 0..8 {
        f.paint(true, vec![]);
    }
    assert_eq!(f.reads.get(), 1);
    assert_eq!(f.writes.get(), 0);
    f.click("Start at login");
    assert_eq!(f.options.state, Some(Ok(Status::On)));
    f.click("Start at login");
    assert_eq!(f.options.state, Some(Ok(Status::Off)));
    assert_eq!(f.writes.get(), 2);
    f.paint(false, vec![]);
    f.current.set(Some(Status::On));
    f.paint(true, vec![]);
    assert_eq!(f.options.state, Some(Ok(Status::On)));
    assert_eq!(f.writes.get(), 2);
}

#[test]
fn errors_never_leave_the_toggle_looking_enabled() {
    let mut f = Fixture::new();
    f.click("Start at login");
    assert_eq!(f.writes.get(), 0);
    f.current.set(Some(Status::Off));
    f.click("Check again");
    f.deny = true;
    f.click("Start at login");
    assert_eq!(f.writes.get(), 1);
    assert_eq!(f.options.state, Some(Ok(Status::Off)));
    f.label("Permission denied");
    f.deny = false;
    f.click("Start at login");
    assert_eq!(f.options.state, Some(Ok(Status::On)));
    assert_eq!(f.options.issue, None);
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[test]
fn replacing_or_removing_an_old_location_is_explicit() {
    let mut f = Fixture::new();
    f.current.set(Some(Status::OtherCopy));
    f.click("Stop starting the other copy");
    assert_eq!(f.current.get(), Some(Status::Off));
    f.current.set(Some(Status::OtherCopy));
    f.options = Startup::default();
    f.click("Start at login");
    assert_eq!(f.current.get(), Some(Status::On));
}

#[cfg(target_os = "macos")]
#[test]
fn pending_approval_cannot_register_twice() {
    let mut f = Fixture::new();
    f.current.set(Some(Status::NeedsApproval));
    f.click("Start at login");
    assert_eq!(f.writes.get(), 0);
    f.click("Remove request");
    assert_eq!(f.current.get(), Some(Status::Off));
}

#[cfg(target_os = "macos")]
#[test]
fn registration_from_an_unlisted_app_requires_a_click_and_an_os_confirmation() {
    let mut f = Fixture::new();
    f.current.set(Some(Status::Unlisted));
    f.deny = true;
    f.paint(true, vec![]);
    assert_eq!(f.writes.get(), 0);
    f.click("Start at login");
    assert_eq!(f.options.state, Some(Ok(Status::Unlisted)));
    assert!(f.options.issue.is_some());
    f.deny = false;
    f.click("Start at login");
    assert_eq!(f.options.state, Some(Ok(Status::On)));
    assert!(f.options.issue.is_none());
}

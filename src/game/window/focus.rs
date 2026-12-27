//! One foreground request per held shortcut. The app may lose its route
//! (disconnect, permissions, settings) without seeing a matching key-up.
use super::Mouse;

pub(super) trait Desktop {
    type Window: Copy + Eq;
    fn foreground(&self) -> Option<Self::Window>;
    fn wheel(&self) -> Option<Self::Window>;
    fn usable(&self, window: Self::Window) -> bool;
    fn pointer_pinned(&self) -> bool;
    fn activate(&self, window: Self::Window);
}

pub(super) struct Hold<D: Desktop> {
    desktop: D,
    previous: D::Window,
    wheel: Option<D::Window>,
    acquired: bool,
}

impl<D: Desktop> Hold<D> {
    pub(super) fn new(desktop: D, previous: D::Window) -> Self {
        Self {
            desktop,
            previous,
            wheel: None,
            acquired: false,
        }
    }

    // Called inside the wheel's viewport, once winit has created its window.
    // Windows can decline activation. Never retry or fight an Alt-Tab.
    pub(super) fn show(&mut self) {
        if self.wheel.is_some() {
            return;
        }
        if let Some(wheel) = self.desktop.wheel() {
            if self.desktop.usable(wheel)
                && self.desktop.usable(self.previous)
                && self.desktop.foreground() == Some(self.previous)
            {
                self.wheel = Some(wheel);
                self.desktop.activate(wheel);
            }
        }
    }

    pub(super) fn poll(&mut self) -> Mouse {
        let front = self.desktop.foreground();
        if !self.desktop.usable(self.previous) {
            return Mouse::Cancel;
        }
        if self.wheel.is_some() && front == self.wheel {
            self.acquired = true;
            return if self.desktop.pointer_pinned() {
                Mouse::Relative
            } else {
                Mouse::Absolute
            };
        }
        if !self.acquired && front == Some(self.previous) {
            Mouse::Waiting
        } else {
            Mouse::Cancel
        }
    }
}

impl<D: Desktop> Drop for Hold<D> {
    fn drop(&mut self) {
        // The original HWND may have disappeared or been recycled. Only
        // hand back focus when we still own it and the target is unchanged.
        if self.wheel.is_some()
            && self.desktop.usable(self.previous)
            && self.desktop.foreground() == self.wheel
        {
            self.desktop.activate(self.previous);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const GAME: u8 = 1;
    const WHEEL: u8 = 2;
    const OTHER: u8 = 3;

    #[derive(Default)]
    struct Fake {
        current: Cell<u8>,
        unavailable: Cell<u8>,
        denied: Cell<bool>,
        pinned: Cell<bool>,
        activations: Cell<usize>,
    }

    impl Desktop for &Fake {
        type Window = u8;
        fn foreground(&self) -> Option<u8> {
            Some(self.current.get())
        }
        fn wheel(&self) -> Option<u8> {
            Some(WHEEL)
        }
        fn usable(&self, window: u8) -> bool {
            self.unavailable.get() != window
        }
        fn pointer_pinned(&self) -> bool {
            self.pinned.get()
        }
        fn activate(&self, window: u8) {
            self.activations.set(self.activations.get() + 1);
            if !self.denied.get() {
                self.current.set(window);
            }
        }
    }
    impl Fake {
        fn press(&self) -> Hold<&Self> {
            self.current.set(GAME);
            Hold::new(self, GAME)
        }
    }

    #[test]
    fn one_request_per_hold_even_across_folder_and_viewport_passes() {
        let desktop = Fake::default();
        for n in 1..=3 {
            let mut held = desktop.press();
            assert_eq!(held.poll(), Mouse::Waiting);
            held.show();
            assert_eq!(held.poll(), Mouse::Absolute);
            held.show();
            assert_eq!(held.poll(), Mouse::Absolute);
            assert_eq!(desktop.current.get(), WHEEL);
            drop(held);
            assert_eq!(desktop.current.get(), GAME);
            assert_eq!(desktop.activations.get(), n * 2);
        }
    }

    #[test]
    fn early_teardown_restores_only_a_still_valid_game() {
        let desktop = Fake::default();
        let mut held = desktop.press();
        held.show();
        drop(held); // Lost a permission before the next input sample.
        assert_eq!(desktop.current.get(), GAME);
        let mut held = desktop.press();
        held.show();
        desktop.unavailable.set(GAME);
        assert_eq!(held.poll(), Mouse::Cancel);
        drop(held);
        assert_eq!(desktop.activations.get(), 3);
    }

    #[test]
    fn a_switch_before_or_during_aiming_never_pulls_the_user_back() {
        for acquire in [false, true] {
            let desktop = Fake::default();
            let mut held = desktop.press();
            if acquire {
                held.show();
                assert_eq!(held.poll(), Mouse::Absolute);
            }
            desktop.current.set(OTHER);
            held.show();
            assert_eq!(held.poll(), Mouse::Cancel);
            drop(held);
            assert_eq!(desktop.current.get(), OTHER);
            assert_eq!(desktop.activations.get(), usize::from(acquire));
        }
    }

    #[test]
    fn only_a_focused_wheel_can_use_relative_motion_while_the_pointer_is_pinned() {
        let desktop = Fake::default();
        desktop.pinned.set(true);
        let mut held = desktop.press();
        assert_eq!(held.poll(), Mouse::Waiting);
        held.show();
        assert_eq!(held.poll(), Mouse::Relative);
        desktop.pinned.set(false);
        assert_eq!(held.poll(), Mouse::Absolute);
        desktop.pinned.set(true);
        desktop.current.set(GAME);
        assert_eq!(held.poll(), Mouse::Cancel);
        drop(held);
        assert_eq!(desktop.activations.get(), 1);
    }

    #[test]
    fn delayed_creation_and_denied_focus_never_authorise_game_mouse_motion() {
        let desktop = Fake::default();
        let mut held = desktop.press();
        desktop.unavailable.set(WHEEL);
        held.show();
        assert_eq!(held.poll(), Mouse::Waiting);
        assert_eq!(desktop.activations.get(), 0);
        desktop.unavailable.set(0);
        desktop.denied.set(true);
        held.show();
        held.show();
        assert_eq!(held.poll(), Mouse::Waiting);
        drop(held);
        assert_eq!(desktop.current.get(), GAME);
        assert_eq!(desktop.activations.get(), 1);
    }
}

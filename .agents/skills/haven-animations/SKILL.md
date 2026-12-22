---
name: haven-animations
description: Add or review native interaction animations in Haven Native. Use when building Rust/egui controls, transitions, overlays or feedback for a new feature, and when fixing motion, layout jumps or unnecessary redraws.
---

# Haven Animations

Start with the action the person just took and the state they need to recognise. Keep the control usable immediately. A microphone, playback or permission change takes effect independently of the animation.

## Choose the motion

Use [src/motion.rs](../../../src/motion.rs) as the source of timing, easing and reduced-motion behaviour. Reuse the closest existing interaction. Introduce a shared constant only when a genuinely different gesture needs it.

- **Hover** — use `HOVER` for a small highlight or lift. Keep the hit target fixed.
- **State change** — use `toggle` with `TAP` and a stable control ID. Apply `smooth` to the position so a second click reverses without a jump. Drive the effect from the actual state so the tray, keyboard and floating controls agree. See [the microphone](../../../src/widgets.rs).
- **Panel** — start `Reveal::open()` once on activation. Sample `amount(ctx, PANEL, TAP)` and call `reverse` on normal dismissal. Measure and constrain the final card before using `around` on its paint layer. Use the edge nearest the trigger as the pivot. See [profiles](../../../src/people.rs).
- **Movement between places** — use `TRAVEL` and real source and destination rectangles. Reverse from the visible position on early dismissal. Drop stale origins when selection, window or access changes. See [photos](../../../src/motion/photo.rs) and [the wheel](../../../src/sounds/radial.rs).
- **Expressive feedback** — reserve `REACTION` for brief, local emphasis. Confirm server-owned actions with the matching event. History, reconnects, retries and other people’s actions should stay quiet. See [chat](../../../src/motion/chat.rs).

## Keep it native

For a reversible highlight, use the response of the control that already handles input. Give each effect on that control its own ID.

```rust
let t = motion::toggle(ui.ctx(), response.id.with("highlight"), selected, motion::TAP);
let ink = p.secondary.lerp_to_gamma(p.accent, motion::smooth(t));
```

Use the existing egui painter, palette, icons and cached textures. Move the artwork inside the reserved space. Keep row height, scroll anchors, hit testing, focus, shortcut handling and accessible labels stable. Scope transient state to the relevant account, conversation, item and viewport. Clear it on teardown. Never keep sensitive media alive for an exit transition.

Sample `progress` while visible and stop requesting frames at rest. Use `ease` for a quick start and gentle landing. Use the [playback clock](../../../src/sounds/control.rs) for functional indicators. Keep click-through overlays passive. Honour `reduced` for custom drawing and leave a readable final state with the same actions available.

## Verify

Exercise the actual control through a normal action, rapid reversal, dismissal and reduced motion. Use synthetic egui input and inspect intermediate and settled shapes or geometry. Check narrow windows, keyboard access and any other surface sharing the action. For chat, compare visible row positions. For overlays, check focus and cancellation. For idle UI, check the transition stops scheduling redraws.

Start with `cargo test --locked -- motion:: sounds::control::` and the affected feature’s tests. Add one regression test for the new behaviour. Run `cargo fmt --check` and `cargo clippy --locked --all-targets --all-features -- -D warnings`. When recording examples, use fictional data. Distinguish simulated coverage from a live device or in-game check.

---
name: haven-dialogs
description: Design, extend or review Haven Native dialogs and modal forms in Rust and egui. Use for settings navigation, searchable pickers, soundboard workflows, editors and confirmations, especially when new options compete with existing controls.
---

# Haven Dialogs

Start from the task the person came here to finish. Trace how they open the dialog, act, back out and return. Read the state owner and the nearest interaction tests. Before adding a control, decide which existing action or group it belongs with. Preserve the shortest path through frequent tasks.

## Choose the navigation

- Keep the left menu column in [Settings](../../../src/desktop/settings.rs). Use the compact icon column with an expandable index when labels would crowd the form. Group related pages by purpose. Filter **only** pages the person can open. Search can point at a subsection. Accept the result on a click or Enter. Typing must be safe.
- For a small set of sibling views, use the [theme picker](../../../src/extensions/ui.rs) pattern. Keep the title and Done in a stable header, then tabs, then any search and filters scoped to that view. Show the result in context where a choice changes appearance. Mark selection with shape, text or a check as well as colour.
- Separate destinations from actions. In the [soundboard](../../../src/sounds/panel.rs), Play stays on the row. Add sound starts a task. Moving or assigning a clip can live in a labelled row menu. Keep the audience and Stop visible during playback.
- A short form can stand alone. A child editor should identify the thing being changed and provide a way back to the originating list or folder. Preserve useful search and selection state on return. Avoid stacking another modal just to fit more fields.

## Compose the native UI

Use [widgets::dialog](../../../src/widgets/dialog.rs) for the modal frame, clipped regions, search, tabs, groups, immediate switches and Done. Use the active palette and [widgets](../../../src/widgets.rs) for icons, buttons, hand cursors and editable fields. Prefer extending one of these helpers when another dialog needs the same behaviour. Follow [Haven Animations](../haven-animations/SKILL.md) for motion and reduced motion.

Use `choice` for a short list of distinct routes such as choosing how to add a sound. Use `choice_frame` when the destination benefits from a real preview such as the current theme. Both give the whole choice one hit area and a keyboard focus ring. Keep form fields and ordinary list rows compact. Use `switch` for a labelled preference, or `row_switch` when the item has a title and other actions. Check coloured icons, numbers and selection marks on both light and dark backgrounds.

Keep the heading, navigation and any essential actions reachable while the body scrolls. Reserve their measured space first. Let short forms fit naturally. Give long lists a bounded, separately identified scroll area. Scope focus, drafts and scroll positions to the relevant session, view and item. A clipped label needs the full text on hover and a meaningful accessible name.

## Respect what an action means

- Use Done for changes already applied. For staged work show Save or the actual action verb, plus Cancel. Keep errors next to the affected step. Never imply a server change succeeded before confirmation.
- Escape backs out of the innermost active interaction first. Check search, recording, selection, unsaved changes and pending writes. Keep stop and cancel available. Verify what happens on a close button, a backdrop click and a session change.
- Check permissions and Streamer Mode before drawing and again when acting. Apply them to search results, shortcuts and context menus too. Keep personal previews distinct from uploads and shared playback.

## Check the flow

Exercise the real controls with synthetic egui input in the [dialog test harness](../../../src/widgets/dialog/harness.rs). Include keyboard focus, mouse clicks, cancellation, re-entry and any permission changes during editing. Check the settled layout at 520 × 480 and a desktop size in light and dark palettes. Inspect long labels, empty and loaded lists, disabled states, scroll reachability and focus after navigation.

Render the [dialog examples](../../../examples/dialogs/examples.json) at both sizes using the [contributor guide](../../../CONTRIBUTING.md#preview-dialogs). Use fictional fixtures. Compare the resulting screens with the [theme picker](../../../src/extensions/themes.rs) and adjacent pages. Run the affected tests and the checks in [AGENTS.md](../../../AGENTS.md). Report which flows were simulated and which were exercised on real devices.

# blitz-shell

_Crate notes. Primary source: the architecture master `doc:architecture` (§Standard Contracts Paint and shell, §Infrastructure Patterns Shell loop, [Shell and windowing])._

## Responsibility
Event loop, windowing and system integration on winit: `BlitzApplication`, `View`, `WindowConfig`, the `BlitzShellProvider` implementation of `ShellProvider`, the AccessKit adapter wiring and a data-URI-only net provider. It is the windowed path — escher's headless driver does not go through it.

## Key integrations

### Consumes from
- winit `=0.31.0-beta.4`, accesskit + accesskit_xplat, arboard (clipboard), rfd (file dialog), blitz-dom, blitz-paint, anyrender window renderers.

### Publishes to
- `BlitzApplication`, `BlitzShellEvent` (Poll, ResumeReady, RequestRedraw, CloseWindow, Accessibility, Embedder, Navigate, NavigationLoad, ResizeSettleCheck), `BlitzShellProxy` (also a `NetWaker`), `View`, `WindowConfig`, `DataUriNetProvider`; re-exports winit `ControlFlow`, `EventLoop`, `EventLoopProxy`, `Window`.

## Internal conventions
- Shell events flow through an mpsc channel drained in `proxy_wake_up`; every window event is followed by a Poll. `BlitzShellProvider` holds its window, the shell's `BlitzShellProxy` and its document's id, and its `request_redraw` sends `BlitzShellEvent::RequestRedraw { doc_id }` through that proxy, so the windowed shell's redraw requests travel through its event loop — an upstream engine change for every document, held by the windowed `seven_guis_native` smoke boot, `focus_redraw` and blitz-shell's unit test `a_redraw_request_reaches_the_receiver_and_wakes_the_loop_once`, which states what it cannot read.
- On a redraw, after resolve, the shell, under `accessibility`, rebuilds the platform tree from the wrapping document when the document's changed set is non-empty and then clears the set — a poll refreshes nothing — through `Document::accessibility_tree` (`AccessibilityState::update_tree(&dyn Document)`), so a wrapper's override reaches the platform tree, while a change of a canvas's declared virtual nodes marks no changed-set entry and so reaches the adapter only at its next rebuild; the tree is also built on `InitialTreeRequested`. Before 2026-10-07 the poll-time refresh never ran. Ratified by the founder, 2026-10-07; a windowed witness is still owed, held by residual `res-llkgqygv` (re-carried at 0.3.0, target: next), at an active assistive technology this version does not reach — no windowed run witnesses the refresh on the dev host (AT-SPI inactive; the stand's windowed binary builds blitz-shell without `accessibility`); its headless halves — the tree the shell hands the adapter, read through `&dyn Document`, and the refresh on a Tab and an Enter — are proven on the stand since 2026-10-14-stand-a11y-assertions (`stand_accessibility_ids`). Window focus and bounds are forwarded to the adapter on every window event.
- Default features: accessibility, clipboard, file-dialog.

## Crate-specific gotchas
- Windows are created invisible and shown after AccessKit initialises (AccessKit panics otherwise); the adapter must exist before first show.
- View's Drop suspends the renderer first (GPU surface outliving its window segfaults on Wayland); windows are dropped before exiting the loop (winit 4135).
- Shortcuts: Ctrl/Meta +/-/0 zoom; Alt+D layout, Alt+H hover highlight, Alt+T taffy tree.
- Event loop, window creation and `downcast_doc_mut` unwrap.

## Entry points for modification
- `src/{application,window,event,accessibility,convert_events,net,lib}.rs`

## Testing this crate
- An in-crate unit test, in `src/event.rs`'s `#[cfg(test)]` module: a redraw request reaching the receiver and waking the loop once; headless behaviour is tested through `blitz-test-harness`.

## References
- `doc:architecture` (the records store) · `.andromeda/harness/docs/services/blitz-dom.md`

# blitz-traits

_Crate notes. Primary source: the architecture master `doc:architecture` §Standard Contracts (Provider traits)._

## Responsibility
Types and traits shared by the other Blitz crates "without circular or unnecessary dependencies": modules devtools, events, navigation, net, node_id, shell. It owns no behaviour beyond `Dummy*` no-op implementations.

## Key integrations

### Consumes from
- keyboard-types (0.8 since the 2026-10-17 upstream sync, while Dioxus 0.7.3 carries its own keyboard-types 0.7, so two versions stand in the graph and a module that glob-imports `dioxus::prelude::*` names the workspace's crate as `::keyboard_types`), cursor-icon, http, url, bytes.

### Publishes to
- `NetProvider::fetch(doc_id, Request, Box<dyn NetHandler>)` + `is_noop()`; `NetHandler::bytes` and, beside it, `NetHandler::error(self: Box<Self>, url: String, error: String)`, a default that does nothing, which a wrapping handler must forward or the failure stops at the wrapper; `NetWaker`; `Request` (a public `initiator`, the URL of the document a sub-resource is loaded for, `None` for a top-level load, set by the consuming builder `initiator`) / `Body` / `FormData`; `AbortController` / `AbortSignal`.
- `NavigationProvider::navigate_to(NavigationOptions)`; `ShellProvider` (redraw, cursor, title, IME, window chrome, clipboard, file dialog — no-op defaults, clipboard reads defaulting to an error and the file dialog to an empty list).
- `UiEvent` (its drag variants `DragOver` — DOM dragenter and dragover to the node under the drag — `DragLeave` — dragleave, also when the drag leaves the document — and `Drop` — drop to the node under the drag, a drop effect taking only where the drag source allows it), `DomEvent`, `DomEventKind` (`from_str` strips `on`, maps `composition` to `Ime`, `change` to `Change` and `scrollend` to `ScrollEnd`; `DomEventKind::ScrollEnd` and `DomEventData::ScrollEnd(BlitzScrollEvent)` carry scroll metrics as non-cancelable, non-bubbling-by-default events, forwarded as `NativeScrollData` in `dioxus-native-dom` and exposed as `onscrollend` in `blitz-vibey-script` `ON_EVENT_TYPES`; `DomEventKind::Change`, after `Input`, and `DomEventData::Change(BlitzInputEvent)` — named `change`, not cancelable, bubbling, with no UI event mapped and no default action — dispatched by blitz-dom after `input` on a select's choice and on a checkbox's or radio's click, a radio only where it was not checked before, a text or range input firing no engine `change`), `EventState`, `BlitzPointerId`, the DataTransfer model — `BlitzDataTransfer` (string and file items with their types and files, `effectAllowed` and `dropEffect`, and a store mode, the operations named by `BlitzDragOperation` and `BlitzDragOperations`) — per-event `cancelable()` / `bubbles()` tables, `BlitzImeEvent`, `BlitzDragEvent` (the pointer coordinates and the shared data transfer of a drag).
- `NodeId` (32-bit slot + 32-bit version, `as_u64()` for AccessKit interop), `Viewport` (`color_scheme`, `window_size`, `hidpi_scale`, `zoom`; its `scale()` hidpi_scale × zoom), `DevtoolSettings`.

## Internal conventions
- `#[non_exhaustive]` on `NavigationOptions` and `Request`; no-op implementations prefixed `Dummy`.
- `BlitzImeEvent` copies winit's IME event so lower crates need not depend on winit.

## Crate-specific gotchas
- `ClipboardError` is a unit struct with a TODO; `NodeId` order is index-then-version (roughly creation order), not document order.

## Entry points for modification
- `src/{net,navigation,shell,events,node_id,devtools}.rs`

## Testing this crate
- No in-crate tests; exercised through blitz-dom and `tests/blitz-tests`.

## References
- `doc:architecture` (the records store) · `.andromeda/harness/docs/services/blitz-dom.md`

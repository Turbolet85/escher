# What Escher can do

This statement is current with Escher 0.4.0, the `build/escher-0.4.0` branch. It is written for a consumer planning
work on Escher, Viola's frontend first. It says what Escher can do, the limits it states, how far its accessibility
reach is proven and what an MCP client carries onward.

The driver's own `help` is the live source for every verb, argument, node key, refusal cause and session error:
`target/debug/escher-session help` answers one line of JSON written from the program's tables, and an MCP client gets
the same from the `help` tool. Where this page and `help` disagree, `help` is right. A CI-script check,
`.github/scripts/test_capability_statement.py`, holds this page's verb and cause names and its counts equal to those
tables.

Every measured claim below names its witness: a check by file name, a CI run, or the chunk report that measured it.
Every limit says how it stands: pinned by a named check, asserted by no check, or unmeasured, with the
residual row that owns it, `res-…`, where one exists.

## What it can do

### The driver

One `escher_driver::Session` holds one headless app instance. Every call on it goes through `Session::run`, which
checks it with `validate` before anything runs. The same session is carried four ways:

- **in process**, by a Rust caller holding the `Session`;
- **over a local unix-domain socket**: `start` · `attach` · `stop` · `call`, wire `v3`, the host ending at `stop` or
  after 1,800 s with no request answered;
- **by the `escher-session` command line**: one command per run, one line of JSON on stdout, no colour and no ESC
  byte, exit `0` accepted · `1` refused · `2` usage · `3` session error;
- **by the `escher-session mcp` role**: an MCP server on its own stdin and stdout, newline-delimited JSON-RPC 2.0
  lines, spawned by the MCP client.

A kept check is a fifth medium, at rest (see Session recording and replay below).

The schema holds seventeen verbs in three levels:

- asked of the held instance: `snapshot` · `click` · `type` · `press` · `advance` · `scroll` · `screenshot` · `lint` ·
  `graph` · `actions` · `layout` · `canvas` · `drag`;
- asked of the session: `start` · `status` · `stop`;
- asked of the tool itself: `help`.

A refused call runs nothing and changes nothing. It names one of eight refusal causes, each with a fixed remedy, in
this order: `unknown-verb` · `malformed` · `not-found` · `stale` · `disabled` · `covered` · `off-screen` ·
`fonts-unavailable`. A session edge ends a command with one of fifteen session errors, each with its kind, meaning
and fixed remedy. The command line has four exit statuses. Arguments are of nine kinds, each bounded: an id of 1 to
1,024 bytes, typed text of up to 4,096 bytes, a key from a fixed list of key names, flags (`shift`, `ctrl`, `full`),
`advance`'s 1 to 60,000 ms, `start`'s app name of 1 to 32 bytes, `part` of 1 to 1,000, `drag`'s CSS-pixel offset
`pixels` of -10,000 to 10,000 (`dx`, `dy`), and `drag`'s interpolated `steps` of 1 to 100 (default 10). A socket request is at most 16,384 bytes,
an MCP request line at most 65,536 and an answer at most 1,048,576.

Witnesses: `stand_session_lifecycle`, `stand_session_state`, `stand_session_fresh`, `stand_act_refused`,
`stand_mcp_tools`; seven_guis' `host_binary`, `cli_commands`, `cli_flow` and `mcp_server`; the `help` text is
checked by escher-driver's own unit tests.

### Stable element ids

Every element of a Dioxus app on Escher has a stable id, computed on demand in four tiers: the author's HTML `id`,
else a path anchored at the nearest keyed element of the same component, else the element's component path, else
its document path. The id stays the same across a re-render, a remount, a fresh process and edits of the code around
the element. It is carried on the element's accessibility node as AccessKit `author_id`, and no engine `NodeId`
crosses any carrier. The check that every element an agent can act on is keyed, `DioxusDocument::unkeyed_actionable`,
runs in process only and has no driver verb.

Witnesses: `stand_element_ids`, `stand_id_persistence`, `stand_id_edits`, `stand_actionable_keys`,
`stand_accessibility_ids`.

### The snapshot

`snapshot` reads the screen as a tree of nodes, each with id · role · name · state · bounds, written under fifteen
node keys. A node's state says whether it reacts to a click, `clickable`: it carries a `click` handler of the app's own
and is no disabled form control; and, written only when true, whether it is the row an open `select` list highlights,
`highlighted`. Its text form is one line per node, nested by indent, under a 10,000-byte budget. A screen over the budget
is read in parts with `snapshot --part` (1 to 1,000): runs of whole lines that concatenate to the whole text. Each
acting verb returns the diff of the screen before and after its step, by stable id: the nodes added, removed and
changed, a changed node's `differs` naming the readings that moved.

Witnesses: `stand_snapshot`, `stand_snapshot_state`, `stand_snapshot_text`, `stand_snapshot_parts`, `stand_diff`,
`stand_act_diff`.

### Acting and settling

`click`, `type`, `scroll` and `drag` name their target by stable id; `press` acts on what holds focus. Each acting verb is one
settled step and returns its diff. An id the screen does not read is refused `stale` when an earlier screen of the
session read it, else `not-found`; a `click`, `type` or `drag` on a target that cannot take it is refused `disabled`,
`off-screen` or `covered`, in that order. `drag` presses on `id` (DOM element, canvas-declared virtual node, or an
overflowing open `select` list's scroll thumb `{select}///thumb`), moves
in `steps` (1 to 100, default 10) interpolated scroll-aware pointer steps to another element (`to`) or by a CSS-pixel
offset (`dx`, `dy`, each -10,000 to 10,000, destination checked against logical viewport bounds), and releases with no
button held; source and destination are validated against one snapshot before any pointer event runs, and `<input type="file">`
is unconditionally refused pre-flight as `disabled` on either source (`id`) or destination (`to`) with zero pointer
events dispatched and `actions()` parity. `type` replaces what a control holds, and on a `select` it chooses the first
enabled option whose label starts with the text, on a `multiple` select that option alone with no click on a row, and
it leaves no list open. A `click` on a drop-down `select` opens its list or closes the one standing, and a `click` on an
open list's row chooses it. A `click` on a list box's row chooses it: a `multiple` select's, or a single select's whose
`size` is above 1. `scroll` brings its target into view through every scrolling box that holds
it and answers `in_view`. The six acting verbs wait on a page load in flight for up to `LOAD_WAIT`, 5 s of wall
time, moving no time on the instance; a step that does not go quiet answers `settled: false` with its busy class.

Witnesses: `stand_act_ids`, `stand_act_keys`, `stand_act_filled`, `stand_act_disabled`, `stand_act_obstructed`,
`stand_act_scroll`, `stand_act_drag`, `stand_select_thumb_drag`, `stand_masks_on_new_answers`, `stand_act_select`, `stand_act_popup`, `stand_act_states`, `stand_settle`, `stand_load_wait`.

### Errors with the action

An acting verb's answer carries `caused` only when its step caused something: one item per panic, boundary error and
kept record, each with its kind, level, source and target, its message cut at 1,024 bytes, its location, an error's
boundary and cause chain, a log's fields and the first handler the step reached. A record's `error` field is kept as
its author wrote it; every other content-named field reads `[redacted]`. Panics come first, then the errors new since
the boundary marks, then records; 16 items are kept and the rest counted in `caused_past`, one entry per kind and
source. A caught panic whose payload the capture did not see still answers a `panic` item, its message the fixed text
`<payload unread>`. A handler `Err` the app's root error boundary takes also shows on the screen, through Dioxus's
default boundary rendering, and reads in `caused` as one error item under the root boundary.

On the stand, the order page is where a driver meets `caused` through ordinary steps. A Submit whose quantity breaks
its rule answers one `error` item under the page's own boundary, which shows only a failure and a Retry, so the rule
is read in `caused` alone. A good Submit answers one `info` log of the page's own, and Export one `panic` item. Every
text the page writes is its own fixed text, with no field.

Witnesses: `stand_act_errors`, `stand_act_error_text`, `stand_order_served`.

### One virtual clock

Every harness-built document reads one virtual clock. `advance` moves the session's clock by exactly `ms` inside one
settled step, and the stand's Timer through its own time step. Two `click`s on one point with no `advance` of at
least 500 ms between them read as a double click.

Witnesses: `virtual_clock_engine`, `stand_virtual_clock`, `stand_act_timer`, seven_guis' `host_timer`.

### Seeded randomness

A run's randomness comes from one seed held as a Dioxus root context. `Harness::from_vdom` provides the default seed 0
where the builder gives none, so two runs of one seed read the same state at every step, in both layout modes and
across processes. No seed crosses a driver carrier: every driver session and every kept check's replay reads the
default seed, and a seed reaches a run only from in-process code that builds its VirtualDom.

A page script's `Math.random` draws from the host unless the code that builds its script document seeds it:
`ScriptDocument::with_seed` gives one splitmix64 sequence per seed. No driver session or stand boot runs page scripts,
so no seed reaches one from a carrier.

Witnesses: `stand_seeded_randomness`, blitz-vibey-script's `seeded_random`.

### The headless screenshot

`screenshot` paints with no display and returns a PNG equal to the harness's raster: the whole screen, or with `--id`
the visible part of one element. It changes nothing. An app with no `sans-serif` font family is refused
`fonts-unavailable` before anything is painted. A password input paints masked in every document.

Witnesses: `stand_act_screenshot`, `stand_screenshot_repeat`, `password_painted_masked`.

### Bundled fonts and one reading on every host

Every stand boot registers one font, the bundled DejaVu Sans, with system fonts off, so every generic family and any
named family that is unavailable lays out in it. The seven served tasks read the same driver answer digests of
`snapshot` (every part), `lint` and `actions` on linux x86_64, windows x86_64 and macOS aarch64, in both layout modes,
at boot and after one acting step. A shot holding page text is not among them: its bytes differ between operating
systems (see Stated limits). A canvas-only shot, whole or cropped to its canvas, is held to one committed digest table
on linux x86_64, windows x86_64 and macOS aarch64, in both layout modes.

The stand's Circle Drawer draws on such a canvas: a widget painted from Rust paints the app's circles and each
circle's diameter as text shaped from the bundled font, and its canvas's element shot after one click is a row of that
digest table. An app's click and double click on an element carrying a widget reach their handlers, the widget still
hearing every pointer event first. Circle Drawer boots in process and is served by `escher-session` across the CLI, socket and MCP carriers.
Each circle it paints is a virtual node `circle-canvas///c{id}`, keyed by the id the app gives the circle when a click
adds it, from 1 and never reused, which `data-circles` carries as each circle's fourth field (`x,y,d,id`); its role is
`Image`, its name `Circle {id}, {d} px`, and its region its bounding square cut to the canvas's 696 × 396 content box.
Undo and redo keep a circle's id, so an undone circle's node reads `stale` and its redo brings it back.
A click inside a circle selects it, the topmost circle holding the point, and adds none; a click elsewhere adds one.
The selected circle reads `selected` and is filled darker. The canvas is one Tab stop: its arrows move the selection
among the circles in declared order, clamped, and Enter opens the diameter dialog on the selected circle; a click
focuses the canvas within its own settled step, so a `click` then a `press` acts on the clicked circle. With the dialog
open the canvas keeps its 700 × 400 and every circle but the one it adjusts reads not enabled; activating `#circle-close`
(by click, Enter or Space) immediately restores focus to `#circle-canvas` with engine, snapshot and accessibility-tree
focus agreeing. A focused element
carrying a widget hears Tab and Shift+Tab, then focus moves on as from any element.

The stand's node-graph app (`seven_guis::stand::boot_node_graph`) boots in process and is served by `escher-session` on a 700 × 400 canvas
(`#ng-canvas`) painted from Rust with four nodes (`node-src`, `node-filter`, `node-merge`, `node-out`), seven typed
input/output ports and curved cubic Bezier wires, applying its camera pan and zoom inside the widget so dragging a
node, pulling a wire port-to-port, panning and zooming each read back in both `snapshot` and `canvas --full`, with
zero unkeyed actionable elements and zero visual lint findings in both layout modes. Its canvas is one Tab stop:
`Home`/`End` selects nodes, `Arrow` keys move the selected node, `Shift+Arrow` pans the surface, `Enter` toggles the
designated auxiliary wire (`port-src-out` → `port-merge-in-b`), `Delete`/`Backspace` removes an added wire, `Tab`
passes through without trapping, and focusable toolbar buttons provide keyboard access to zoom, reset, node selection
and wire toggling. Arbitrary port-pair wiring is pointer `drag` only, and zooming uses focusable toolbar buttons
(or in-process wheel) rather than character keys outside `KEY_NAMES`.

Witnesses: `stand_bundled_font_families`, `stand_cross_os_readings`, `stand_canvas_cross_os`,
`stand_circle_drawer_canvas`, `stand_canvas_click`, `stand_circle_nodes`, `stand_node_graph`, `stand_keyboard`.

### The visual lint

`lint` reads the held screen for six defects: overlap, clipped, truncated, off-screen, zero-size and contrast. It
returns one finding per defect, each holding a stable id, a closed defect word and numbers only, and changes nothing.
On the stand the four lean tasks read 0 findings at boot: an option or a group of a closed `select`, which reads the
select's own bounds, overlaps nothing, while a `multiple` select's rows are linted like any element. After twelve
Creates the last CRUD row, `crud-person-14`, reads `clipped` inside `crud-list`.

A canvas element is also read inside: each label its widget paints — a glyph run — whose ink box, its glyphs' outline
bounds read from the run's own font, is not inside its region reads `truncated` on the canvas element, once per label,
its `text` the ink box and its `visible` the part inside the region. The region is the canvas's content box, cut by
every clip, layer or mask the widget pushed around the run and by the element's own clip region. It rides the existing
`truncated` word: no new defect word, reason key or field. Circle Drawer reads no finding at boot, after a click and at
12 and 100 circles. Its stated limits, asserted by no check: a pushed clip, layer or mask path is read as its bounding
box, so a label outside a non-rectangular clip but inside its box reads clean; a canvas under a transform reads its
labels from its client rect's top left, unrotated and unscaled; a glyph with no outline adds nothing to the ink box;
and a canvas element the snapshot does not list is not linted.

Canvas-owned virtual nodes (`{owner}///{key}` whose parent element carries a custom widget) are checked for
`off-screen`, `clipped` and `zero-size` only, emitting the virtual id in the finding; `overlap`, `truncated` and
`contrast` are skipped on virtual nodes, and non-canvas synthetic virtual nodes such as an open `<select>`'s
`{select}///thumb` stay excluded.

Witnesses: `stand_lint`, `text_extent`, `stand_canvas_lint`, `virtual_nodes_as_elements`, `stand_node_graph`.

### The UI graph

`graph` reads the held screen's UI graph and changes nothing. Each node a snapshot lists, by its stable id, names the
component that rendered it, the handlers it carries now (read from the vdom, `mounted` included) and, for each handler,
the registered states it writes; an option or a group of a `select` names the select as its owner, the element whose
handler serves it. Each registered state names the component that registered it, the handlers the app declares write
it, the writes a run confirmed or flagged and the components that read it, each named once: an agent finds a state's reading nodes by joining
those names to the nodes' `component`, and each such node names the state among its `reads`. An app registers a signal by `use_graph_state` (the stand's
`use_graph_signal`), declaring with it the handlers that write it: the graph shows those declared writes from boot,
confirms each once a run of the handler writes the state, and flags `undeclared` a write no declaration names and
`unconfirmed` a declared write once the handler has run and no run of it wrote the state. The stand's seven tasks
register their signals, and once each of their handlers has run no write reads a flag. On Cells at boot the whole
`graph` answer is 293,869 bytes, its bulk the 676 data cells' declared `click` writes, listed on each cell's node from
boot. A graph whose answer is over 10,000 bytes is read in parts, as a snapshot is: `graph --part N` (1 to 1000) answers
a run of whole nodes within 10,000 bytes with `part` and `parts`, part 1 by default, and the parts' nodes in order are the
whole graph's; part 1 carries every registered state, and a later part's empty `states` means read part 1. A graph
within the budget, asked no part, answers whole as before.

The stable-id grammar reserves a fifth form for a virtual node, a target an owner element's own handler serves inside
it: `{owner}///{key}` (`virtual_node_id`), a separator no other id can hold. A canvas's taken virtual nodes carry
it: each enters the accessibility tree as a child of its canvas's node, with its declared role, name and disabled
state, and the snapshot and its diff read it from there, its bounds mapped from its canvas's content box through every
transform on the canvas's containing-block chain (exact under translate and scale, axis-aligned bounding box under
rotation). `click` and `drag` take such an id and act where it shows on its canvas, with widget pointer events
inverse-transformed into the canvas's content-box frame, refused `disabled`, `off-screen`,
`covered`, `not-found` or `stale` in the one order. The UI graph holds each, owned by its canvas with no handler
or read of its own; `actions` lists each with its canvas as owner; `layout` takes its id and places it by `app`
inside its canvas (reporting transformed `bounds` alongside untransformed `laid_out`/`placed.at` and the canvas's
`shifts`); handler coverage lists a node's `click` under its own id, owned by its canvas, wherever the
canvas carries a `click` listener, exercised where a replayed accepted `click` named that id, the dispatch counting
the canvas's listener under the canvas's id; and exploration acts on each as on every listed node. Each of these
answers carries its id and no declared name. No walk writes the form. Circle Drawer's circles and the pan/zoom stand
surface's canvas nodes are the stand's virtual nodes. An overflowing open drop-down `select` list also exposes its scroll thumb as `{select}///thumb`
(`ScrollBar`, fixed engine name `"Scroll thumb"`, `layout` placer `SelectList`, owned by the `select`, with no
coverage `click` synthesis).
Witnesses: `virtual_nodes_as_elements`, `virtual_nodes_in_every_read`, `stand_circle_nodes`, `stand_select_thumb_drag`, `stand_pan_zoom`, `stand_canvas_pointer_frame`.

Witnesses: `stand_graph`, `stand_non_lean_tasks` (the `clickable` count per task), `dioxus_runtime_probe`.

### What can be done here

`actions` reads what an agent can do on the held screen now, and changes nothing. It lists each actionable node in the
snapshot's order: a focusable element, one of an interactive role, one carrying a handler now (read from the vdom,
`mounted` left out), or one an owner's handler serves, as a select serves its options and groups. Each node names its
stable id, its owner and `keyed`, whether its id is an author key. It also names each verb a call can name it by:
the verb table's instance verbs that take an id, today `click` · `type` · `scroll` · `screenshot` · `layout` ·
`canvas` · `drag`, `layout` always without a cause and `canvas` without one on an app that can paint text. A verb that would
be accepted now carries no cause. One that would be refused carries the cause the call would return, decided by the
same check the call's own run meets before it acts, so the two agree by construction. `unkeyed_actionable` reads the
same actionable rule, its listener reading the current handlers. At boot the seven served screens list 2, 7, 3, 11,
678, 2 and 4 nodes (Counter, the flight booker, the Timer, CRUD, Cells, the load page, the order page). For every listed node and verb on
the four lean tasks, and on a stated Cells and load-page subset, the listed answer equals the real call's.

Witnesses: `stand_actions`, `stand_mcp_tools`, dioxus-native-dom's actionable tests.

### Handler coverage

`escher-session coverage <app> <check>...` lists the handlers no kept check exercised. It is a role of the command
line, not a verb: it reads each kept check its paths name, replays each on a fresh session of the app, reads the UI
graph at boot and after every replayed step, and answers one line of JSON, `{"unexercised":[…],"checks":n,"held":m}`.
Each unexercised handler is named by its node's stable id, its owner where it has one, and its event; `mounted` is
left out. A handler is exercised when a replayed dispatch reached it, recorded by the bridge as the event is handed to
the app, so it holds on an app that registers no state and on a handler whose own run removes its element. A step
refused before it ran exercises nothing. A path that cannot be read, a file that is no check or is past 1,048,576
bytes, and a check of another app are refused `malformed`, with nothing of the path or the file written back. In
process the reading is `escher_driver::handler_coverage`.

Witnesses: `stand_handler_coverage`, seven_guis' `cli_commands` and `host_log`.

### Session recording and replay

A session started with `--record <dir>` keeps its answered calls as one owner-only replayable check, `check-{n}.json`
(`0600`) in a `0700` directory. A `type` into a masked control is kept as a fixed stand-in, never its text, and a
shot is kept without its pixels. `Check::replay` runs a kept check again through `Session::run` alone and stops at the
first step whose acceptance or answer differs. The two committed Counter checks under `tests/blitz-tests/checks/` are
the one public exception to owner-only.

Witnesses: `stand_session_recording`, `stand_replay`, seven_guis' `recording`.

### Starting in a state

A session held in process can start in a named fixture state of its app instead of at boot. A state is static data
the app owns, `escher_driver::Fixture`: a name and the driver calls that reach it from boot. `Fixture::named` finds
one in the app's table by its whole name, and any other name is refused `UnknownState`. `Session::reach` runs each
call through `Session::run` and stops at the first one refused or left unsettled, naming its index. The stand names
three states, through `seven_guis::stand::start_in`: CRUD's `fourteen-people` and `person-selected` and the flight
booker's `return-flight`. Each reads as the same state reached by hand from boot. A recording attached before the
reach keeps its steps as ordinary steps, so the kept check replays from boot.

Witnesses: `stand_start_in_state`, escher-driver's fixture tests.

### Exploring an app

A breadth-first exploration in process: `escher_driver::explore` takes a boot and a step budget, from 1 to 10,000
acting calls, and drives every action the `actions` reader offers on each screen it reaches. Each path of calls runs
on a fresh session the boot starts, every call through `Session::run`, and the call driven for a node is the one
`actions` judged. The verbs are the table's id-taking instance verbs whose result holds no image, no layout reading
and no canvas reading, read by field kind: today `click`, `type` and `scroll`. A screen reached before is not explored again. The report names each path's calls and how it
ended: accepted, refused by its cause, a caught panic (`Panicked`), or a re-reach that diverged. A refused or panicked
path is not explored further, and the exploration goes on. Given a directory, each path is kept as an owner-only check,
whose opening record now states its format, `"format":1`, a check without one reading as format 1. The checks hold
no `screenshot` step and replay holding.

Witnesses: `stand_explore`, escher-driver's explore and recording tests.

### A component alone

One component renders alone with the props its caller gives, in process only and on no carrier, through
`Harness::from_component_alone` or the stand's `seven_guis::stand::boot_alone` at the stand's viewport, font and
seed, and its reading matches the same component's reading inside its app.

Witnesses: `stand_component_alone`, blitz-test-harness's constructor test.

### Why an element sits where it does

`layout --id <id>` answers why that element sits where it does at its size, on every carrier — the session socket,
the command line, MCP and a kept check — and in process as `Session::layout`, read by `BaseDocument::layout_reason`
from the layout and style the engine already holds. The answer names the
placing algorithm (`Block`, `Flex`, `Grid`, `Table`, `Inline`, `Float`, `Absolute`, `Fixed`, `Root`, `Select`,
`SelectList`), the element it was placed in by stable id and its offset there, each scroll and transform that moves it
(`Scroll`, `Transform`), and per axis the cause of its size (`Style`, `Min`, `Max`, `FlexGrow`, `FlexShrink`,
`Stretch`, `Grid`, `Table`, `Replaced`, `Content`, `Layout`) with the computed `size`, `min`, `max` and flex inputs.
It holds ids, closed words and numbers, never page text or a style value as written. Its `bounds` are the snapshot's.
An element the snapshot lists for which the engine reads no reason, such as one styled `display: contents`, which
has no box of its own, is placed by `unexplained` at its snapshot bounds, in no container. A canvas's virtual node is
placed by `App { canvas }`, at its region's offset from the canvas's border box, with the canvas's shifts and
each size cause `Layout`; the engine is never asked of the region. The id resolves as a call's
does, refused `stale` or `not-found`. It runs no step and changes nothing, waits on no load and leaves one `command`
line recording its verb, and, refused, its cause. Written as one line of JSON, its words are kebab-case (`flex`,
`select-list`, `flex-grow`, `min-content`) and a computed length is a word or an object keyed `px`, `percent` or
`calc`. Its stated limits are the engine read's: a node with a transform reads the bounding box of its mapped box.

Witnesses: `layout_reason`, `stand_layout`, `stand_mcp_tools`, `stand_replay`, seven_guis' `cli_commands` and
`mcp_server`, escher-driver's layout and JSON tests.

### A canvas read as data

`canvas --id <id>` reads the draw commands an app's widget paints into a canvas element, on every carrier — the
session socket, the command line, MCP and a kept check — and in process as `Session::canvas`, read by blitz-paint's
`custom_widget_scene`, which paints the widget once more into a recording outside any raster. By default it answers
a summary: `canvas`, the content box's `width` and `height`, the commands counted per kind (`layer` · `clip` · `mask`
· `pop` · `fill` · `stroke` · `glyphs` · `shadow`), the deepest layer nesting and a digest of the full dump. With
`--full` it answers the commands themselves as `text`, one line per command in paint order, a fixed word then
`key=value` pairs, a layer's commands indented under it and closed by `pop`, every number rounded to 1/1000, so two
reads of one state answer the same bytes and two states diff line by line. Each line ends ` node={k}`, the 1-based
index, among the canvas's taken virtual nodes in declaration order, of the node whose region holds the centre of the
command's bounds and whose own centre lies nearest it, ties to the first declared, or ` node=-` for none: a layer push
or pop, a command that draws nothing, or one no region holds. A command's bounds are its shape's bounding box under
its transform, a glyph run's ink box (its origins' box where no glyph has an outline) and a box shadow's rect; the
tag is a number, never a node's id or name, under a key no other pair of a line holds. No text is read: a glyph run crosses as
its glyph count, its font size, its brush, the box of its glyph origins and a 64-bit digest of its glyph ids, and
each font and image as an index into `fonts` and `images`, a digest of its bytes, never the bytes or a family name.
A full answer over 10,000 bytes reads in parts of whole lines (`--part`), `fonts` and `images` in part 1 alone. An
element with no widget answers `canvas` false. It runs no step, changes nothing and waits on no load; an app with no
`sans-serif` family is refused `fonts-unavailable`.

Measured on Circle Drawer, in both layout modes and held to one committed table: the summary reads 166 to 172 bytes;
the full text reads 59 bytes at boot, 562 after one circle, 6,190 at 12 circles and 51,656 at 100, where the answer
reads in six parts, each within the budget. Circle Drawer is proven in process and served by `escher-session` across the CLI,
socket and MCP carriers, alongside the test-only canvas page. Each of Circle Drawer's circles' fill, stroke and label reads its own circle's index, at 12
and at 100 circles. Its stated limits: a layer's filter is read as set or not, its parameters not read; a changed
command still reads in a line diff as one line removed and one added, the two carrying one ` node=`, which names its
node; and the index is positional — a node that takes another's place in the list reads that index, and nodes of one
region read the first's, so Circle Drawer's circles standing on one region read index 1 alike.

Witnesses: `stand_canvas_commands`, `stand_canvas_carriers`, `stand_circle_nodes`, `stand_mcp_tools`, seven_guis'
`cli_commands` and `mcp_server`, escher-driver's canvas and JSON tests.

### Pan and zoom under a transform

Transformed DOM elements and canvas virtual nodes report their mapped target bounds through every transform on their
containing-block chain: exact under translate and scale, and an axis-aligned bounding box under rotation. Pointer events
targeting a transformed canvas are inverse-transformed into the canvas's content-box frame before reaching the custom
widget, skipping non-invertible transforms such as `scale(0)` cleanly without panic or phantom click synthesis. Agents
pan via `drag` and zoom through accessible app controls or, in process, via wheel input (`Harness::wheel_at`). A
200-node release pan/zoom cycle is held to a 50 ms median latency budget in both layout modes, with an in-path slowdown
red-control check proving the budget fails when exceeded.

Witnesses: `stand_pan_zoom`, `stand_canvas_pointer_frame`.

### Engine behaviours every document gets

Escher changed the engine, for every document and not the stand alone, in these ways:

- **a range input model**: arrows, `Home` and `End` step it, a pointerdown sets it, each change fires one `input`
  event;
- **keyboard activation**: Enter and Space on a focused button and its kin dispatch a click;
- **click focus**: a click focuses a button or a select;
- **a single-choice `select` model**: arrows, `Home`, `End` and typeahead;
- **a `select` list**: a click, Enter and Space open a list the engine paints over the page, past any box that clips the
  select, in every document and through every renderer that paints with `blitz-paint`. Its rows are the select's own
  options, a labelled group's header among them; arrows, `Home`, `End` and typed text move a highlight; Enter, Space, Tab
  and a click on a row choose, one `input` then one `change`; Escape, a second click, a click outside, which goes on to
  what it landed on, and the page scrolling close it with no event. Focus stays on the select, whose tree node states
  `expanded` and, while the list is open, names the highlighted option as its active descendant;
- **`size`** on a `multiple` select makes it that many rows tall, the rest scrolling, and a single select whose `size`
  parses above 1 is a list box that many rows tall with no popup: its rows have boxes of their own, a click on a row
  chooses it alone, its arrows, `Home`, `End` and typed text choose a row and bring it into view, Enter and Space open
  nothing, its tree node reads `ListBox` with no `expanded`, and it may stand with nothing chosen;
- **a `multiple` `select` model**: its rows have boxes of their own and take a click, plain, with Ctrl or Meta and with
  Shift; its arrows, `Home` and `End` choose a row alone, with Shift span and with Ctrl or Meta move the current row; a
  Space flips the current row; typed text chooses its match alone; each change fires one `input` and one `change`, a
  Dioxus handler reading the set through `evt.values()`; through the driver `press --ctrl` holds the host's action key
  (⌘ on macOS, Ctrl elsewhere), so the arrows with it move the current row and a `press space` flips it, building a set
  of rows that are not adjacent;
- **`optgroup`**: its options are in its select's list, chosen by keys and text, a disabled group's rows skipped and left
  out of a form's entries;
- **`inert`** is honoured: an inert subtree is skipped by Tab, passed through by a hit and left out of the
  accessibility tree, and a node that holds focus when it comes under `inert` gives focus up at the mutator's flush, with
  no `blur` fired;
- **the tree's focus** is the window when the focused node was not built, so the tree never names a node it does not
  hold;
- **`disabled`** is read by its presence on a form control alone;
- **`change`** fires on a checkbox and, where its state moved, on a radio, after their `input`;
- **a native checkbox or radio** states its own checked state as `toggled` where its role is checkable;
- **a transform** moves what a box clips: `visible_region` reads a clipping box where its transforms show it, and a box
  under a transform with no inverse takes no hit.

Witnesses: `range_input_interaction`, `stand_act_range`, `stand_keyboard`, `select_interaction`, `select_popup`,
`select_popup_painted`, `stand_act_popup`, `stand_act_select`,
`inert_subtree`, `focusability_updates`, `checkable_change_event`, `accessibility_states`, `visible_region_transformed`,
`hit_non_invertible_transform`, `open_state`.

The snapshot, its text, parts and diff, and the actionable-key check stand behind the default `accessibility`
feature, which escher-driver names unconditionally.

### The stand it is proven on

Everything above is proven on the 7GUIs stand: its nine served `escher-session` tasks — the four lean tasks (counter,
flight booker, timer, CRUD), Cells, the load page, the order page, Circle Drawer and Node Graph — together with the
in-process stand boots (the pan/zoom benchmark surface `boot_pan_zoom` and one component alone `boot_alone`). All are
booted headless at a pinned 800 × 600 viewport, scale 1.0, Light, with one bundled font, DejaVu Sans. Every boot is
offline but the load page's, whose one stylesheet fetch an in-process stand-in answers. Author ids stand on all nine
served tasks. Cells' current cell states `aria-selected="true"` and no other cell states it, so the snapshot
reads that cell alone `selected`; pinned by `stand_cells_served`.

### Building against it

Escher is a Rust 2024 workspace with `rust-version` 1.91.0. Its version, 0.4.0, is kept apart from the crates' shared
workspace version, 0.3.0-beta.6. The engine stack runs on Stylo 0.25.0, Taffy 0.16.1 from crates.io (zero git
dependencies in `Cargo.lock`) and Dioxus 0.7.3. The escher crates set `publish = false`, so a consumer reaches them from
the repository, not from crates.io.

## Stated limits

### Readings the tool states as off

The driver's own refusal texts state three readings that are off:

- **`covered` beside a box clipped on one axis.** A box clipped on one axis stops a hit at its whole padding box, so an
  element lying outside it along the axis it does not clip can read `covered` though it shows. Pinned by
  `stand_act_obstructed` and `hit_clipped_at_scrolling_box`.
- **`covered` on a box with no width or height.** Such a box is hit at its centre on the element that holds it, so it
  can read `covered` though nothing covers it. Stated in the tool's text; asserted by no check.
- **An element in a rotated box's corner.** Under a rotation a box's visible part reads as the bounding box of its
  rotated padding box, so an element in a corner it does not show can read in view. Pinned by
  `visible_region_transformed`.

### Pinned by a check

- **The boolean model's two limits.** A mixed toggle reads unpressed, and a grammar or spelling error reads invalid.
  These are pinned at unit and engine level only: dioxus-native-dom's unit tests and the engine's accessibility
  checks. No stand screen shows either.
- **Only `click`, `drag` and `layout` take a virtual node; `lint` checks three defects on canvas virtual nodes.**
  `type`, `scroll`, `screenshot` with an id and `canvas` read a canvas's virtual node `not-found` (`res-qytby7yb`), and
  `actions` lists those four so; `lint` checks canvas-owned virtual nodes for `off-screen`, `clipped` and `zero-size`
  (emitting `{owner}///{key}` in the finding) while skipping `overlap`, `truncated` and `contrast` and excluding
  `<select>///thumb`, so Circle Drawer's overlapping circles still read no finding at 12 and 100 circles. A virtual
  node's `keyed` reads false (`res-7ohmiyz4`). Pinned by `virtual_nodes_in_every_read`, `virtual_nodes_as_elements`,
  `stand_circle_nodes` and `stand_node_graph`.
- **Node-graph stand app keyboard limits.** On the node-graph stand app (`boot_node_graph`), arbitrary port-pair
  wiring is pointer `drag` only (`Enter` toggles the designated auxiliary wire `port-src-out` → `port-merge-in-b`),
  and zooming through the driver uses focusable toolbar buttons (`Tab` + `Enter`/`Space`) rather than character keys
  outside the twelve-key `KEY_NAMES` table. Pinned by `stand_node_graph`.
- **A virtual node's `covered`.** A virtual node reads `covered` by an element over its region's centre, or by a node
  its canvas declares later whose region holds that centre. A region is the bounding box its canvas declares, so a
  later Circle Drawer circle's square corner covers a circle its disc does not reach. Pinned by
  `virtual_nodes_as_elements` and `stand_circle_nodes` (residual `res-pxx3gh66`).
- **The current circle is read from `selected` alone.** Circle Drawer's canvas holds focus while its arrows move the
  selection: no circle is the tree's focus and the engine reads no `aria-activedescendant`, so an assistive technology
  learns the current circle from `selected`, as on the CRUD list. Pinned by `stand_circle_nodes` and
  `stand_keyboard` (residual `res-tqhvbdmq`).
- **A canvas label's region is the content box.** The lint reads a canvas label against the content box and the clips
  around it, never against its circle or its virtual node, so a diameter label wider than its circle reads no
  `truncated` finding. Pinned by `stand_circle_nodes` (residual `res-wto72ffy`).
- **A virtual node's `clickable`.** A virtual node's `clickable` reads false. Pinned by `virtual_nodes_as_elements`
  (residual `res-77aoengs`).
- **A custom widget cannot keep `Tab`.** A focused element carrying a custom widget hears `Tab` and `Shift+Tab`, then
  focus moves on via the engine's `Tab` default action. Pinned by `stand_canvas_click` and `stand_keyboard` (residual
  `res-rgkzi5mu`).
- **Canvas layer filters and positional `node=` index.** `canvas --full` reads a layer's filter as a presence flag only,
  without filter parameters (`res-n35ffmjz`), and each draw line's `node=` index is positional (1-based in declaration
  order, ties to the first), so a node taking another's place reads that index and co-located nodes read index 1 alike
  (`res-kbg342xd`). Pinned by `stand_canvas_commands` and `stand_circle_nodes`.
- **`drag` refuses `<input type="file">`.** A `drag` naming `<input type="file">` as source (`id`) or destination (`to`)
  is unconditionally refused pre-flight as `disabled` with zero pointer events dispatched and matching `actions()`
  reporting. Pinned by `stand_masks_on_new_answers`.
- **A transformed canvas's virtual nodes under rotation.** A canvas virtual node's bounds map through every transform on
  its canvas's containing-block chain: exact under translate and scale, axis-aligned bounding box under rotation, with
  inverse-transformed content-box pointer coordinates forwarded to the widget (non-invertible `scale(0)` skipped
  without panic or phantom click synthesis) and untransformed `laid_out`/`placed.at` alongside transformed `bounds` in
  `layout`. Pinned by `stand_pan_zoom` and `stand_canvas_pointer_frame`.
- **The layout read's size rule.** The cause of a size is a stated rule, first match wins, read at 1/64 px. Vertical
  writing modes are read on physical axes against the physical properties. A `calc()` length reads its resolved px
  alone. A size an `aspect-ratio` derives reads `Layout` unless an earlier rule matches, and `Layout` is the reading
  wherever no rule singles out one cause. A box's offset and its rect are each snapped to 1/64 px, so their sum can sit
  one unit from the rect. Pinned by `layout_reason` and `stand_layout`.
- **`text_extent`, which the lint reads.** RTL and vertical text read as left-to-right horizontal lines, and a
  transformed box reads at its client rect. Pinned by `text_extent`. Vertical writing modes are in no default feature
  set.
- **The focus fixup fires no `blur`.** A node that holds focus when it comes under `inert` gives focus up at the
  mutator's flush, and one that no longer shows gives it up after the next layout; neither fires a DOM `blur` or
  `focusout`. Pinned by `inert_subtree` and `focus_fixup_unshown`.
- **The `select` model's limits.** An option of a closed select is not clicked: a driver click on one is refused
  `covered`, under a group too, and an agent clicks the select first, then the option. A list inside an iframe stays
  there. Pinned by `select_interaction`, `select_popup` and `stand_act_select`.
- **How the highlight is read.** While a single select's list is open, the tree names the highlighted option as the
  select's active descendant, the engine writing it itself and never reading a page's `aria-activedescendant`; the
  snapshot reads that row `highlighted`, and a highlight move marks the changed set, so an acting call's diff names
  it. The lint's `contrast` reads a highlighted row at its painted pair, the pair a `multiple` select's chosen row
  reads at the default sheet. What an assistive technology reads of it is unmeasured. Pinned by `select_popup`,
  `select_popup_painted`, `stand_act_popup` and `stand_lint`.
- **The list's thumb and one row height.** An overflowing open list paints its scroll thumb immediately on open with a
  contrast stroke and exposes it as `{select}///thumb` (`ScrollBar`, `"Scroll thumb"`); `drag` on the thumb scrolls the
  list without shifting highlight, choosing an option or closing the popup, alongside keys, the wheel and `scroll`. All
  rows take one height, the tallest row's, measured at opening and never shorter than the select's own line, so a row
  with a larger authored font is painted whole. Pinned by `select_popup`, `select_popup_painted` and
  `stand_select_thumb_drag`.
- **`change` on a text input and a range.** They fire `input` and no `change`. Pinned by `text_range_no_change_event`.
- **The UI graph's reach.** Only states an app registers are graphed. A handler's writes before it runs are what its
  declaration states, so only as true as the code it names; a handler the session never runs keeps its declaration
  unconfirmed and unflagged, and a conditional write a run skipped reads `unconfirmed` until a run takes it. A write
  no handler made — a tick of the Timer's time step, a `mounted` handler, a task outliving its event — names no handler.
  A reader is a component, so every node it rendered reads its state; a state names a reading component once, and a
  state only the app root reads is named in its nodes' `reads` alone, since the app root carries no component name. `clickable` reads an element's own `click`
  handler, not a bubbled one or a native activation. Pinned by `stand_graph` and dioxus-native-dom's graph tests.
- **Handlers inside a canvas are not counted.** Handler coverage counts the UI graph's DOM listeners on agent-visible
  nodes, so the handlers a canvas dispatches inside one listener are invisible to it; virtual nodes extend the count
  rather than redefining it. A canvas's virtual node carries no handler in the graph; coverage lists its `click` under its
  own id wherever its canvas carries a `click` listener, read exercised only where a replayed `click` named the
  node's id, while a click on the canvas's own id that lands inside a node's region counts the canvas's listener
  alone. Pinned by `stand_handler_coverage`, `virtual_nodes_in_every_read` and `stand_circle_nodes` (residual
  `res-jx5wf3sg`).
- **A handler on no screen a replay reached is not listed.** The graph reads the screen at boot and after each
  replayed step, so a handler that only a screen no replay showed carries is in no reading. Pinned by
  `stand_handler_coverage`.
- **A dispatch an ancestor stops counts its innermost listener alone.** The reached record reads whether a dispatch was
  stopped, once, after it returns: an unstopped bubbling dispatch counts every listener of its chain, a stopped one its
  innermost listener alone, and a non-bubbling event its target alone. Where an ancestor stops the event, the listeners
  between it and the target ran yet read unexercised. Pinned by dioxus-native-dom's reached tests and
  `stand_handler_coverage`.
- **Accepted is not acting.** `actions` answers whether a call would be accepted, not what it would do: `type` reads
  accepted on any enabled, visible, uncovered node, a button included, since the call's only check is the one a
  `click` meets. `press` and `advance` act on focus and the clock, so no node lists them. Pinned by `stand_actions`.
- **Engine items in `caused` on a tracing build.** An engine-sourced `caused` item, such as a failed stylesheet fetch's
  warning, exists only in a build that compiled the engine's `tracing` feature. A check asserts such items only on that
  build, read through the engine's own constant, and runs on both builds. Pinned by `stand_act_error_text`.
- **A shot's PNG bytes.** They repeat byte for byte on one host. With document text they differ between linux x86_64
  and macOS aarch64, as measured at CI#39225375577 and again at CI#45189342642, where windows x86_64 read linux's
  bytes. A canvas-only shot reads the same bytes on all three hosts, pinned by `stand_canvas_cross_os`. A check
  compared byte for byte across operating systems holds no shot of page text.
- **Canvas text across hosts.** Text an app paints on a canvas is byte-equal across hosts only with its glyph origins
  on whole device pixels, because the CPU renderer snaps glyph origins differently on Apple hosts (CoreGraphics' grid)
  than elsewhere (Skia's). Circle Drawer places each glyph of a diameter on a whole device pixel; drawn at fractional
  origins its 12 px label read 37 differing pixels on macOS aarch64. Pinned by `stand_canvas_cross_os` (residual
  `res-ieayznir`).
- **A click lands at an element's centre.** A driver `click` lands at the centre of its target, so an agent adds
  Circle Drawer circles only at the canvas's centre: a second click there selects the circle the first added, and with
  no `advance` it is a double click (offset or point-to-point motion on a canvas uses `drag`). `off-screen` is not read
  on Circle Drawer: with the dialog open the page moves 39 px at most, and no circle's centre leaves the view. Pinned by
  `stand_circle_drawer_canvas`.

### Asserted by no check

- **Unpaged diffs and findings.** An acting verb's diff and a lint's findings are not paged: on a large screen either
  can pass 10,000 bytes, held only by the 1,048,576-byte answer bound. `snapshot --part`, `graph --part` and
  `canvas --full --part` page over 10,000 bytes, while acting diffs and lint findings stay unpaged. As measured at
  escher-0.2.0/chunks/2026-10-20-large-screen-in-parts/report.md.
- **An unpaged actions answer.** `actions` takes no argument and answers the whole screen at once. Cells at boot reads
  151,025 bytes for 678 nodes, held only by the answer bound. A `click` in the overlay scrollbar band of a box just
  scrolled reads accepted and dispatches nothing until the scrollbar fades.
- **The `select` model's other limits.** A `multiple` select with no `size` lists every row; Ctrl+A is not modelled. A
  controlled app must
  write `selected` back, or a choice reverts. A single-choice select shows its chosen option's label alone. The windowed
  list is read and not run: no test launches a window.
- **`caused` carries an app's own text.** Its messages and fields cross as their author wrote them, the `error` field
  included, scrubbed by field name alone, so an app that writes the caller's typed text into a record echoes it in the
  answer. The scrub by name is pinned by `stand_act_error_text`; no check asserts an echo.
- **The buffered render's same-render limit.** A task polled during a Dioxus render acts on the document as the
  previous render left it. A `MountedData` handle exists only for a node the document holds, so a task awaiting the
  handle of a node its handler shows focuses it once that render has replayed; a handle to a node the same render
  removes acts on it before the removal, which then leaves focus on the root element. Pinned by
  `dioxus_runtime_probe`. A task that wakes itself while it waits for such a handle is polled again inside the same
  render, so it spins there and the handle never comes; asserted by no check.
- **Zoom by wheel or gesture has no driver verb.** The driver keeps its seventeen verbs and exposes no dedicated wheel
  or pinch-gesture verb; agents pan via `drag` and zoom through accessible app controls and keyboard shortcuts, while
  in-process wheel zoom (`Harness::wheel_at` -> `onwheel`) is pinned by `stand_pan_zoom`.
- **Unlinted canvas geometry and labels.** Canvas lint checks label truncation against the content/clip region only; it
  does not lint zero-area canvas shapes (`res-5aosveco`), canvas draw commands wholly outside their region
  (`res-6djljwev`), canvas label contrast against painted fill (`res-afru4fnu`), or overlapping canvas labels
  (`res-zahb4t5s`).
- **OS file-drop input has no harness reach.** Drops from other applications enter only through `blitz-shell`'s windowed
  drop source with no headless harness reach (`res-2zajbqhg`), and the Dioxus dropped-file reader (`BlitzNativeFileData`
  and `NativeDragData`) is unexercised by tests (`res-jczchrrm`).
- **A declaration change reaches a windowed adapter late.** A change of what a canvas declares marks nothing, so a
  windowed platform adapter receives it only at the next redraw that finds the changed set non-empty; every driver
  reading is current, the snapshot building the tree on every read.
- **The bounded record of ids.** The session keeps the last 4,096 ids its screens read, to tell `stale` from
  `not-found`. Past that bound a once-read id can read `not-found`.
- **Selectors that never match.** `:focus-visible`, `:valid`, `:invalid`, `:required` and `:target` always read false.
- **The Dioxus bridge.** Focus and blur events are not queued. IME events are not handled. Animation and transition
  event data are `unimplemented!()`, among twelve event-data conversions that are.
- **Loading pages.** No verb takes a URL. The engine reads `file:` URLs with no path restriction and has no request
  timeout; the load wait bounds the driver. There is no same-origin or CORS check. A document handed no providers runs
  on the no-op defaults.

### Platform and carriers

- **Unix only.** The socket host, its client and session recording are unix only and answer `Unsupported` elsewhere.
  A session held in process and the MCP stdio role run elsewhere too.
- **A state in process only.** No fixture state crosses the command line, MCP, the session socket or a kept check's
  form; a session starts in one only in process.
- **A seed in process only.** No verb, argument, command-line flag, MCP tool field, kept-check key or span field
  carries a seed, so every driver session and every kept check's replay reads the default seed 0; a seed reaches a
  run only from in-process code that builds its VirtualDom.
- **An exploration in process only.** No verb, role, argument or carrier reaches `explore`, and it follows no
  navigation: a harness-built session has no navigation provider, so a navigating action loads nothing. No explored
  path holds a `screenshot` step. A caught panic's payload is never read, though the std panic hook still prints it in
  the process that catches it. A session whose step panicked is dropped. A path deeper than a kept check's 400 records
  ends its recording. `explore` drives `click`, `type` and `scroll` on DOM elements and canvas virtual nodes (via
  `click`), while intentionally excluding `drag` (a multi-id / pixel-offset verb).
- **The session state directory.** It is named by the caller, owner-only, holds the socket alone, and is removed at
  `stop` or idle expiry.
- **WebAssembly.** The wasm builds of the examples are browser-target builds through Trunk. The driver does not run on
  them.

### Telemetry

Escher's telemetry has a hand-verified two-span driver set: `command` (`verb`, `cause`, `settled`, `busy`, `passes`,
`added`, `removed`, `changed`) and `tool_call` (`tool`, `ending`), whose fields hold closed words, booleans and counts
only, never an id, name, typed text or screen content. 0.4.0's `canvas` and `drag` verbs added no new span or span field
and ride both spans scrubbed at `trace` (`stand_act_spans`, `host_log`, `mcp_log`). The sink writes to stderr only, and
at the default `warn` it prints no driver line. Records from targets outside its two prefix sets are dropped at every
level, a third-party WARN or ERROR included; the rest are scrubbed. The scrub's limits:

- the chained std panic hook prints the raw panic message;
- `log.file` on a bridged `js_console` record can carry a host path;
- the upstream apps' `fmt::init()` and the WPT runner's logger are unscrubbed.

Both binaries of the seven_guis package log `service.name=seven_guis`. There is no OTel export or trace propagation,
and no log schema or log file. Engine tracing is behind each crate's `tracing` feature, while escher's spans are
ungated. A paged `part` read through the host's sink, `serve cells` at `trace`, reads 0 id and 0 name needles under
both builds, as measured at escher-0.2.0/chunks/2026-10-25-cold-agent-bar/report.md.

Witnesses: `stand_act_spans`, `telemetry_scrub`, `telemetry_drop`, `telemetry_stdout_silent`,
`telemetry_panic_hook`, seven_guis' `host_log` and `mcp_log`.

### Not built

- A settle verb, or a reply naming the busy source.

### Unmeasured

- Windowed end-to-end runs, and typed text in the windowed binary's log.
- Reduced-motion handling, observed absent.
- A canvas shot under another SIMD level of the CPU renderer, at a scale other than 1.0, or holding gradients, images,
  clips, blends or a larger glyph set.
- The engine's Web Platform Tests conformance. One report-only reading exists: `css/cssom-view` moved from 966 to 967
  subtests passed of 2,292 run.

## Accessibility reach

The target is tier 0: WCAG SC 2.1.1 (keyboard), SC 1.4.3 (contrast) and SC 2.4.3 (focus order). No other criterion
is claimed as met. The three are proven headless on the stand: by `stand_keyboard` (each lean task's Tab order, Enter
and Space on each stand button, Cells' and Circle Drawer's one-stop composites, Circle Drawer's `#circle-close` focus
restoration to `#circle-canvas`, and Node Graph's 7-stop Tab sequence), `stand_node_graph` (Node Graph's keyboard
controls), `stand_contrast` (every stand control's text and background pair, row for row, including Circle Drawer and
Node Graph) and `stand_accessibility_ids`.

The `a11y` CI leg runs twenty-five files and read 27 · 243 · 0 · 2 (result lines · passed · failed · ignored — 25 test
files plus 2 spawned socket-host subprocesses in `stand_node_graph` and `stand_select_thumb_drag`, 243 passed, 0 failed,
2 ignored socket-host helpers) on CI#47367588896 (2026-12-04) and on the dev host. It is no required status check.
Fifteen of its files also run three rounds in `stand-repeat`.

Contrast: the stand's accent controls are white on `#3a5ce5` at 5.47, on its hover shade at 6.83 and on its active
shade at 8.27, against SC 1.4.3's 4.5. The lint's `contrast` defect uses the same reader and the same exempt rule.

What is not reached:

- **What an assistive technology reads is unmeasured.** No stand binary builds a platform accessibility adapter
  (probe 0, as measured at escher-0.2.0/chunks/2026-10-24-a11y-re-read/report.md). The windowed witness is owned by
  the residual row `res-llkgqygv`, re-carried at 0.4.0 (target: next); it is owed at an active assistive technology,
  which this version does not reach. The platform adapters have their
  own gaps: Android's `set_focus` and `set_window_bounds` are empty, Windows' `set_focus` and macOS'
  `set_window_bounds` are no-ops.
- **A focused control that no longer shows gives focus up after the next layout.** A control hidden while it holds
  focus, by `hidden`, `display: none` or `visibility: hidden` or `collapse`, on it or a container, gives focus up with
  no `blur`, the engine's, the snapshot's and the tree's focus agreeing on none, and Tab and Shift+Tab skip a control
  that does not show. Three limits stand: a programmatic `set_focus_to` on a hidden control holds until the next
  layout, a rule that reads focus (`:focus-within`) restyles one resolve later, and a control whose own
  `:focus-within` rule hides its container still takes Tab and loses it at the next layout. Pinned by
  `focus_fixup_unshown` and `key_press_after_container_lost_its_box`.
- `aria-activedescendant` is unread from a page (SC 4.1.2, outside tier 0), pinned by
  `accessibility_active_descendant_unread`; an open `select` list's select names its highlighted option as its active
  descendant, written by the engine itself (`select_popup`).
- Descriptions (`aria-describedby`, `aria-description`) reach the platform adapter only, never the snapshot.
- A `role` attribute reaches the tree through the engine's one role-name mapping; role, name and state mappings live in
  the engine's accessibility module.
- No skip link, focus ring, screen-reader or windowed reach is claimed.

## What an MCP client carries onward

The `escher-session mcp` role's trust boundary is the MCP client that spawned it and holds its stdin and stdout. There
is no authentication beyond holding that stdio, no listener and no port. The socket carrier likewise has no
authentication beyond its `0700` state directory and `0600` socket.

A tool result carries:

- element ids and accessible names, a canvas's virtual node's `{owner}///{key}` id and declared name among them;
- control values, with a password's and a file input's value as a fixed mask;
- snapshot text and diffs;
- a shot as an MCP `image` block (a PNG, base64), with any password input painted masked;
- a lint's findings: ids (including canvas-owned virtual node ids `{owner}///{key}` for `off-screen`, `clipped` and
  `zero-size`, never declared names, text or engine `NodeId`), closed defect words and numbers;
- a UI graph: ids, component names, registered state names, handler event names, closed flag words and booleans, never
  a state's value — a virtual node's id among the ids, never its declared name;
- an actions answer: ids, owner ids, verb names, closed cause words and booleans, never a value or typed text — a
  virtual node's id among the ids, never its declared name;
- a layout answer: ids, closed words and numbers, never page text or a style value as written — a virtual node's id
  among the ids, never its declared name;
- a canvas answer: closed words, numbers and 64-bit digests — a glyph run's count, size, brush, origins' box and ids
  digest, and each font and image as an index and a digest of its bytes — never a glyph id, page text, a font's or
  an image's bytes or a family name;
- an acting verb's `caused`, where its step caused something: each panic's, boundary error's and kept record's
  message, location, boundary, cause chain and fields as their authors wrote them, the `error` field kept within the
  text bound and every other content-named field redacted;
- a pre-flight `drag` refusal on `<input type="file">`: crosses MCP as `"isError": true` with `disabled` and zero
  filename or path bytes (`stand_masks_on_new_answers`).

No description crosses any driver carrier, since descriptions go to the platform adapter only.

What the client does with a result is the client's, a model provider included. Escher's boundary ends at the stdio
it answers on.

The latest measured cold-agent live run is the 2026-12-05 run, through the `claude` client 2.1.337 (`claude-opus-5-5`)
and the operator's own login. All nine served stand apps reached the model provider (the four lean tasks, Cells, the
load page, the order page, Circle Drawer and Node Graph): ids, names and values in snapshot texts, paged parts and
diffs; canvas draw-command summaries and virtual-node reads; graph, actions and layout answers; a lint's findings; one
screenshot; and the acting answers' `caused` text, the order page's authored messages among it. It was one run with the
seventeen tools: it passed, all nine apps met, in 89 tool calls with 0 wrong against a bar of at most 5 % wrong. Among
them were one `lint`, one `screenshot`, one `advance`, one `graph`, one `actions`, one `layout`, one `canvas` and one
`drag`, two part reads, three openings of a select's list and two accepted acts on virtual nodes. Its `caused_by_kind`
read 1 `panic`, 1 `error` and 1 `log`, and no refusal was counted under any cause. Its verdict holds counts, booleans
and closed words only.

A cold agent's MCP carrier reaches no handler coverage, start in a state, exploration, component alone, seed or font
choice. Each is proven headlessly: by `stand_handler_coverage`, `stand_start_in_state`, `stand_explore`,
`stand_component_alone`, `stand_seeded_randomness` and `stand_bundled_font_families`.

Earlier runs: the 2026-11-18 run drove seven apps with fifteen tools, in 76 calls with 0 wrong, through the `claude`
client 2.1.327; the 2026-10-25 run drove six apps with twelve tools, in 66 calls with 0 wrong, through the `claude`
client 2.1.308; the 2026-10-15 run drove the four lean tasks with the eleven tools of its day.

## Where each claim is proven

The checks named above live in `tests/blitz-tests/tests/` and `examples/seven_guis/tests/`, one file per behaviour.
They run in these CI legs (`.github/scripts/ci-leg.sh`):

- **`test`**: the whole workspace, on linux, macOS and windows.
- **`a11y`**: the twenty-five accessibility files.
- **`stand-repeat`**: the `stand_*` files, seventeen named blitz-tests targets and seven_guis' eight process checks,
  three rounds under a zero-failure budget; with 81 `stand_*` files, seventeen named blitz-tests targets and seven_guis'
  eight process checks it read 337 · 1873 · 0 · 57 on CI#47367588896. Among the seventeen: `visible_region_transformed`,
  `hit_non_invertible_transform`, `open_state`,
  `checkable_change_event`, `text_range_no_change_event`, `select_popup`, `select_popup_painted` and
  `transformed_client_rect`, whose `a_target_inside_a_translated_scrolling_box_reads_inside_its_visible_region` holds
  the transformed box's reading.
- **`ci-scripts`**: the CI-script checks, this page's pin among them.

The open list's highlight — its active descendant, the `highlighted` reading, its painted pair in the lint — and its
one row height, the tallest row's, are proven by `select_popup`, `select_popup_painted`, `stand_act_popup` and
`stand_lint`. The UI graph and the `clickable` reading are proven by `stand_graph`, a `stand_*` file of the `test` and
`stand-repeat` legs; the graph read in parts by `stand_graph`'s
`cells_reads_in_parts_each_within_the_budget_and_together_the_whole_graph`, over MCP by `stand_mcp_tools`, in a kept
check by `stand_replay` and through the binary by seven_guis' `cli_commands`. `press --ctrl` building a set of rows
that are not adjacent is proven by `stand_act_select`'s `a_press_with_ctrl_builds_a_set_of_rows_that_are_not_adjacent`. The `actions` read is proven by `stand_actions`, a `stand_*` file of the same two legs. Handler
coverage is proven by `stand_handler_coverage`, a `stand_*` file of the same two legs, and through the binary by
seven_guis' `cli_commands` and `host_log`, a dispatch the editor stops by
`an_enter_the_cell_editor_stops_leaves_the_grids_keydown_unexercised` and, through the binary,
`an_enter_the_cell_editor_stops_leaves_the_grids_keydown_unexercised_through_the_coverage_role`; a kept `actions` step's replay by `stand_replay`. A start in a named state is
proven by `stand_start_in_state`, a `stand_*` file of the same two legs. An exploration is proven by `stand_explore`,
a `stand_*` file of the same two legs. The layout read is proven by `layout_reason` and by `stand_layout`, a
`stand_*` file of the same two legs, and the `layout` verb on every carrier by `stand_layout`, `stand_mcp_tools`,
`stand_replay` and seven_guis' `cli_commands` and `mcp_server`. Errors with the action are proven by
`stand_act_errors`, `stand_act_error_text` and, on the order page, `stand_order_served`, seeded randomness by `stand_seeded_randomness`, the bundled fonts by
`stand_bundled_font_families` and the one reading on every host by `stand_cross_os_readings`, the canvas shot on every host by
`stand_canvas_cross_os`, Circle Drawer's canvas by `stand_circle_drawer_canvas`, an app's click and double click on a
canvas and Tab passing a focused canvas by `stand_canvas_click`, a canvas read as data by `stand_canvas_commands` and the `canvas` verb on every carrier
by `stand_canvas_carriers`, a canvas label past its region read by the lint by `stand_canvas_lint`, Circle Drawer's
circles as virtual nodes, the canvas answer grouped by node and their selection, keys, `covered` and `disabled`
readings by `stand_circle_nodes`, Circle Drawer's dialog-close focus restoration to `#circle-canvas` by `stand_keyboard`
and `stand_circle_nodes`, virtual nodes across every read by `virtual_nodes_as_elements` and
`virtual_nodes_in_every_read`, `drag` by `stand_act_drag`, select-list thumb drag by `stand_select_thumb_drag`,
pan/zoom under transforms and the 200-node 50 ms release speed budget by `stand_pan_zoom` and
`stand_canvas_pointer_frame`, the node-graph stand app by `stand_node_graph`, Cells' current cell read `selected` by
`stand_cells_served`, on the `Test (windows)` and `Test (macos)` jobs as well, a component alone by
`stand_component_alone`, and the masks on the graph, actions and layout answers plus `<input type="file">` pre-flight
`drag` refusal by `stand_masks_on_new_answers`, each a `stand_*` file of the `test` and `stand-repeat` legs (with
`virtual_nodes_as_elements` and `virtual_nodes_in_every_read` among the named `stand-repeat` targets).

The 0.2.0 requirement record is `WITNESSES_020` in `stand_requirement_sweep`: nine rows, 49 witnesses. The 0.3.0
requirement record is `WITNESSES_030` in `stand_requirement_sweep`: sixteen rows, 74 witnesses. The 0.4.0 requirement
record is `WITNESSES_040` in `stand_requirement_sweep_040`: fourteen rows, 61 witnesses proving `v040-01` through
`v040-14` headlessly, while `v040-15` is proven by the measured 2026-12-05 0.4.0 cold-agent live run.

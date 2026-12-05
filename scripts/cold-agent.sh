#!/usr/bin/env bash
# The cold-agent run pipe: starts a fresh agent session whose only tools are the driver's own MCP server (the built
# `escher-session mcp`, keeping each session it starts as a check under record/), gives it the stand's nine apps —
# the four lean tasks, Cells, the load page, the order page, Circle Drawer and Node Graph — captures the session as a stream-json transcript, counts its wrong
# calls and its calls per verb from the server's own tool_call span lines, judges the wrong calls against the
# founder's bar, reads completion from the tool's own snapshot answers, reads that each started app left its kept
# check, replays the check the agent wrote on a fresh server and writes a verdict. Four verbs, each printing JSON
# lines and exiting 0 success · 1 the verb ran and failed · 2 usage · 3 a precondition is unmet. Run it from the
# repository root after `cargo build --locked -p seven_guis --bin escher-session`. State lives in target/cold-agent/
# only: verdict.json, events.jsonl, transcript.jsonl, client.log, server.log, check.json and record/ (owner-only, its
# kept checks parsed and never printed or copied). The session runs from a per-run mktemp -d directory whose path names
# nothing, removed after the run. scripts/cold-agent.ps1 delegates here on Windows.
set -euo pipefail

VERBS=(run status cleanup logs)
TASKS=(stand)
STATE_DIR=target/cold-agent
BINARY=target/debug/escher-session
read -r -d '' STAND_PROMPT <<'PROMPT' || true
Use only your tools. The stand has nine apps: counter, flight booker, timer, CRUD, cells, the load page, the order page, circle drawer and node graph. Work on one app at a time: start it, reach its goal, take a snapshot of its final screen, then stop it before you start the next app.

The goals:
1. Counter: the display reads 3. Before acting, read its UI graph.
2. Flight booker: a return flight is booked, departing 24.12.2026 and returning 31.12.2026, the return flight chosen on its flight type control. Before acting, ask what can be done on its screen. Choose the return flight by opening the flight type list and clicking its option. Before you stop it, take a screenshot of its final screen.
3. Timer: the duration is set to 10 seconds, and time is passed until the elapsed time reads 10.0s.
4. CRUD: the person Ada Lovelace is added, Roman Tisch's surname is changed to Tischler, and Hans Emil is deleted. Ask where its people list sits and why it has its size.
5. Cells: cell A0 holds 5, cell B1 holds the formula =A0*2 and reads 10, and cell Z25 holds the formula =B1+1 and reads 11. Before you stop it, run one visual lint of its screen and snapshot every part of its final screen holding those cells. Do not ask the cells app for its UI graph or for what can be done on it, as both answers are very large.
6. Load page: its resource is loaded and its message is shown.
7. Order page: an order is placed and its message shows. Its first submit fails; read what that action caused to find out why, then fix it. Before you stop it, press its export control once.
8. Circle drawer: add a circle to the drawing area, select that circle, and read the drawing area's canvas draw commands.
9. Node graph: connect the Source output port to the Merge input B port by dragging so the graph holds 4 wires, and zoom in once.

Finally, reply with a check as the LAST thing in your reply: one fenced ```json block holding a JSON array of steps, each {"tool": <a tool name without its server prefix>, "arguments": {...}, "expect": [texts]} ("arguments" and "expect" optional). Run in order on a fresh server, the steps must redo all nine tasks from fresh sessions, starting and stopping each app in turn; each app's part ends with a snapshot step whose "expect" lists texts from that screen which prove the task is done, before that app is stopped.
PROMPT

usage() {
    echo "usage: $0 <verb> [task]" >&2
    echo "verbs: ${VERBS[*]}" >&2
    echo "run tasks: ${TASKS[*]}" >&2
    exit 2
}

# Every event and the verdict are encoded by python's json module. No transcript text, tool argument, tool result,
# final reply or check step is copied into either: the verdict carries counts, booleans and closed words only.
read -r -d '' EVENTS_PY <<'PY' || true
import datetime, json, os, queue, re, subprocess, sys, threading

STATE = "target/cold-agent"
EVENTS = os.path.join(STATE, "events.jsonl")
VERDICT = os.path.join(STATE, "verdict.json")
TRANSCRIPT = os.path.join(STATE, "transcript.jsonl")
SERVER_LOG = os.path.join(STATE, "server.log")
CHECK = os.path.join(STATE, "check.json")
RECORD = os.path.join(STATE, "record")
PREFIX = "mcp__escher__"
VERBS = ("snapshot", "click", "type", "press", "advance", "scroll", "screenshot", "lint", "graph", "actions", "layout", "canvas", "drag", "start", "status", "stop", "help")
TOOLS = {PREFIX + verb for verb in VERBS}
ACTING = {"click", "type", "press", "advance", "scroll", "drag"}
ACTING_TOOLS = {PREFIX + verb for verb in ACTING}
SPACER = "task-header-spacer"
# Each app's done state as its snapshot text reads it: every `contains` text present, no `lacks` text.
DONE = {
    "counter": (['Paragraph "3" id="counter-value"'], []),
    "flight-booker": (['Paragraph "Booked return flight: 24.12.2026 → 31.12.2026" id="flight-booked"'], []),
    "timer": (['Paragraph "Elapsed: 10.0s" id="timer-elapsed"', 'Unknown "10.0s" id="timer-duration-value"'], []),
    "crud": (['ListBoxOption "Lovelace, Ada"', 'ListBoxOption "Tischler, Roman"'], ['id="crud-person-0"']),
    "cells": (['GenericContainer "10" id="cell-B1"', 'GenericContainer "11" id="cell-Z25"'], []),
    "load": (['Paragraph "Loaded" id="load-done"'], []),
    "order": (['Paragraph "Order placed" id="order-status"'], []),
    "circle-drawer": (['Image "Circle 1, 40 px" id="circle-canvas///c1" enabled selected'], []),
    "node-graph": (['Unknown "nodes=4 wires=4 ', ' zoom=1.25" id="ng-status"'], []),
}
APPS = tuple(DONE)
# The verbs whose accepted calls the verdict counts, each a capability the run must exercise at least once: the
# visual lint, the screenshot, time passed, the UI graph, the actions, the layout, the canvas read and pointer drag.
COUNTED = ("lint", "screenshot", "advance", "graph", "actions", "layout", "canvas", "drag")
# The driver's eight refusal causes, in the schema's order. A refusal is counted by the closed cause word its command
# span line records, which only an instance verb's call writes: a session verb the server refuses itself writes no
# command line, so these counts read instance-verb refusals alone and may sum below refused_calls.
# The three closed kinds of what an acting step caused, each counted once per accepted acting answer holding an item
# of that kind; the run must meet every one.
CAUSED_KINDS = ("panic", "error", "log")
CAUSES = ("unknown-verb", "malformed", "not-found", "stale", "disabled", "covered", "off-screen", "fonts-unavailable")
# The founder's wrong-call bar: at most this percentage of the run's tool calls may be wrong. The founder kept 0.2.0's
# 5 % for 0.3.0 and 0.4.0.
WRONG_CALL_BAR_PCT = 5
MAX_CHECK_BYTES = 65536
MAX_CHECK_STEPS = 400
REPLY_BOUND = 30
FENCE = re.compile(r"```json[ \t]*\r?\n(.*?)```", re.DOTALL)
SPAN_FIELD = re.compile(r' (tool|ending)="([a-z-]+)"')
CAUSE_FIELD = re.compile(r' cause="([a-z-]+)"')
KEPT = re.compile(r"check-([0-9]+)\.json")
NODE_LINE = re.compile(
    r'^(?P<indent>[ \t]*)(?P<role>\S+) "(?P<name>(?:[^"\\]|\\.)*)" id="(?P<id>[^"]+)"(?P<tail>[^\r\n]*)(?P<eol>\r?\n)?$'
)


def now():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def emit(event, append=True):
    line = json.dumps(event, ensure_ascii=False)
    print(line, flush=True)
    if append:
        with open(EVENTS, "a", encoding="utf-8", newline="\n") as f:
            f.write(line + "\n")


def json_lines(name):
    records = []
    try:
        with open(name, encoding="utf-8", errors="replace") as f:
            for line in f:
                try:
                    record = json.loads(line)
                except ValueError:
                    continue
                if isinstance(record, dict):
                    records.append(record)
    except OSError:
        pass
    return records


def load_json(name):
    try:
        with open(name, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return None


def blocks(record, kind):
    message = record.get("message")
    content = message.get("content") if isinstance(message, dict) else None
    return [b for b in content if isinstance(b, dict) and b.get("type") == kind] if isinstance(content, list) else []


def text_of(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "".join(b["text"] for b in content if isinstance(b, dict) and isinstance(b.get("text"), str))
    return ""


def strings(value):
    if isinstance(value, str):
        return [value]
    if isinstance(value, dict):
        return [s for v in value.values() for s in strings(v)]
    if isinstance(value, list):
        return [s for v in value for s in strings(v)]
    return []


def isolated(init, root_name):
    if init is None:
        return False
    servers = init.get("mcp_servers")
    named = root_name.casefold()
    return (
        isinstance(init.get("tools"), list)
        and set(init["tools"]) == TOOLS
        and len(init["tools"]) == len(TOOLS)
        and isinstance(servers, list)
        and len(servers) == 1
        and isinstance(servers[0], dict)
        and servers[0].get("name") == "escher"
        and servers[0].get("status") == "connected"
        and init.get("skills") == []
        and init.get("slash_commands") == []
        and init.get("apiKeySource") == "none"
        and bool(named)
        and not any(named in s.casefold() for s in strings(init.get("cwd")) + strings(init.get("memory_paths")))
    )


def span_counts():
    log = []
    try:
        with open(SERVER_LOG, encoding="utf-8", errors="replace") as f:
            log = f.readlines()
    except OSError:
        pass
    lines = [line for line in log if ' span="tool_call" ' in line]
    refused = sum(1 for line in lines if ' ending="refused" ' in line)
    errors = sum(1 for line in lines if ' ending="error" ' in line)
    accepted = {verb: 0 for verb in COUNTED}
    for line in lines:
        fields = dict(SPAN_FIELD.findall(line))
        if fields.get("ending") == "accepted" and fields.get("tool") in accepted:
            accepted[fields["tool"]] += 1
    by_cause = {cause: 0 for cause in CAUSES}
    for line in log:
        cause = CAUSE_FIELD.search(line) if ' span="command" ' in line else None
        if cause is not None and cause.group(1) in by_cause:
            by_cause[cause.group(1)] += 1
    return len(lines), refused, errors, accepted, by_cause


def paged(text):
    """A paged snapshot's answer line read as (text, part), or None for any other answer."""
    try:
        line = json.loads(text)
    except ValueError:
        return None
    if (isinstance(line, dict) and set(line) == {"text", "part", "parts"} and isinstance(line["text"], str)
            and isinstance(line["part"], int)):
        return line["text"], line["part"]
    return None


def screen_text(text):
    """The screen text an answer holds: a paged answer's own text, else the answer as it is."""
    page = paged(text)
    return page[0] if page is not None else text


def done(app, text):
    contains, lacks = DONE[app]
    return all(t in text for t in contains) and not any(t in text for t in lacks)


def patch_paged(parts, answer):
    """Apply accepted acting-call diffs (`changed` role/name and `removed`) to already-snapshotted paged parts only.
    No-op on unpaged screens; never synthesizes nodes from unsnapshotted parts; superseded by any later snapshot."""
    if not parts or 0 in parts or not isinstance(answer, dict):
        return
    raw_removed = answer.get("removed")
    removed = {nid for nid in raw_removed if isinstance(nid, str)} if isinstance(raw_removed, list) else set()
    raw_changed = answer.get("changed")
    changed = {}
    if isinstance(raw_changed, list):
        for node in raw_changed:
            if isinstance(node, dict) and isinstance(node.get("id"), str):
                role = node.get("role") if isinstance(node.get("role"), str) else None
                name = node.get("name") if isinstance(node.get("name"), str) else None
                if role is not None or name is not None:
                    changed[node["id"]] = (role, name)
    if not removed and not changed:
        return
    for part_no, text in list(parts.items()):
        out = []
        touched = False
        for line in text.splitlines(keepends=True):
            m = NODE_LINE.match(line)
            if m is not None:
                node_id = m.group("id")
                if node_id in removed:
                    touched = True
                    continue
                if node_id in changed:
                    role, name = changed[node_id]
                    new_role = role if role is not None else m.group("role")
                    quoted = json.dumps(name, ensure_ascii=False) if name is not None else f'"{m.group("name")}"'
                    line = f'{m.group("indent")}{new_role} {quoted} id="{node_id}"{m.group("tail")}{m.group("eol") or ""}'
                    touched = True
            out.append(line)
        if touched:
            parts[part_no] = "".join(out)


def tasks_met(transcript, uses):
    """The apps whose done state the latest snapshot answers read while the app was started: a whole screen's last
    answer, or the latest answer of each part read of a screen read in parts (kept current by accepted acting diffs on
    already-snapshotted parts), joined in part order."""
    started = None
    last = {}
    for record in transcript:
        if record.get("type") != "user":
            continue
        for block in blocks(record, "tool_result"):
            name, arguments = uses.get(block.get("tool_use_id"), (None, {}))
            accepted = block.get("is_error") is not True
            if name == PREFIX + "start" and accepted:
                app = arguments.get("app")
                started = app if isinstance(app, str) and app in DONE else None
                if started is not None:
                    last[started] = {}
            elif name == PREFIX + "stop" and accepted:
                started = None
            elif name == PREFIX + "snapshot" and accepted and started is not None:
                text = text_of(block.get("content"))
                page = paged(text)
                if page is None:
                    last[started] = {0: text}
                else:
                    last[started].pop(0, None)
                    last[started][page[1]] = page[0]
            elif name in ACTING_TOOLS and accepted and started is not None:
                try:
                    answer = json.loads(text_of(block.get("content")))
                except ValueError:
                    answer = None
                if answer is not None:
                    patch_paged(last[started], answer)
    read = {app: "".join(parts[n] for n in sorted(parts)) for app, parts in last.items()}
    return [app for app in APPS if app in read and done(app, read[app])]


def part_reads(transcript, uses):
    """The accepted snapshot calls whose arguments name a part."""
    count = 0
    for record in transcript:
        if record.get("type") != "user":
            continue
        for block in blocks(record, "tool_result"):
            name, arguments = uses.get(block.get("tool_use_id"), (None, {}))
            if name == PREFIX + "snapshot" and "part" in arguments and block.get("is_error") is not True:
                count += 1
    return count


def list_opens(transcript, uses):
    """The accepted click and press answers whose diff holds an option row moved by its bounds alone. A select's list
    that opens, or closes with no choice, moves its rows' bounds and nothing else, so a count above 0 means a list was
    opened in the run (a close implies an earlier opening); a choice, by `type` or by a row's click, also changes the
    row's `selected` and is not counted."""
    count = 0
    for record in transcript:
        if record.get("type") != "user":
            continue
        for block in blocks(record, "tool_result"):
            name, _ = uses.get(block.get("tool_use_id"), (None, {}))
            if name not in (PREFIX + "click", PREFIX + "press") or block.get("is_error") is True:
                continue
            try:
                answer = json.loads(text_of(block.get("content")))
            except ValueError:
                continue
            changed = answer.get("changed") if isinstance(answer, dict) else None
            if isinstance(changed, list) and any(
                    isinstance(node, dict) and node.get("role") == "ListBoxOption" and node.get("differs") == ["bounds"]
                    for node in changed):
                count += 1
    return count


def virtual_node_acts(transcript, uses):
    """The accepted acting tool calls targeting a virtual node (`///` in `id` or `to`). Never copies any argument or
    id into the verdict or events."""
    acting_tools = {PREFIX + verb for verb in ACTING}
    count = 0
    for record in transcript:
        if record.get("type") != "user":
            continue
        for block in blocks(record, "tool_result"):
            name, arguments = uses.get(block.get("tool_use_id"), (None, {}))
            if name not in acting_tools or block.get("is_error") is True:
                continue
            target_id = arguments.get("id")
            target_to = arguments.get("to")
            if (isinstance(target_id, str) and "///" in target_id) or (
                    isinstance(target_to, str) and "///" in target_to):
                count += 1
    return count


def caused_by_kind(transcript, uses):
    """Per closed kind word, the accepted acting answers whose `caused` list holds an item of that kind. Nothing of an
    item but its `kind` is read."""
    counts = {kind: 0 for kind in CAUSED_KINDS}
    for record in transcript:
        if record.get("type") != "user":
            continue
        for block in blocks(record, "tool_result"):
            name, _ = uses.get(block.get("tool_use_id"), (None, {}))
            if name not in {PREFIX + verb for verb in ACTING} or block.get("is_error") is True:
                continue
            try:
                answer = json.loads(text_of(block.get("content")))
            except ValueError:
                continue
            caused = answer.get("caused") if isinstance(answer, dict) else None
            if not isinstance(caused, list):
                continue
            kinds = {item.get("kind") for item in caused if isinstance(item, dict)}
            for kind in CAUSED_KINDS:
                if kind in kinds:
                    counts[kind] += 1
    return counts


def started_in_order(transcript, uses):
    """The app of each accepted start, in order."""
    apps = []
    for record in transcript:
        if record.get("type") != "user":
            continue
        for block in blocks(record, "tool_result"):
            name, arguments = uses.get(block.get("tool_use_id"), (None, {}))
            if name == PREFIX + "start" and block.get("is_error") is not True:
                apps.append(arguments.get("app"))
    return apps


def recording(starts):
    """(kept checks, whether each accepted start left one kept check opening with its app's start record, in
    order). A kept check is parsed here and never printed or copied."""
    try:
        names = os.listdir(RECORD)
    except OSError:
        return 0, False
    numbered = sorted((int(m.group(1)), name) for name in names for m in [KEPT.fullmatch(name)] if m)
    opened = []
    for _, name in numbered:
        kept = load_json(os.path.join(RECORD, name))
        first = kept[0] if isinstance(kept, list) and kept else None
        is_start = isinstance(first, dict) and first.get("tool") == "start" and isinstance(first.get("arguments"), dict)
        opened.append(first["arguments"].get("app") if is_start else None)
    return len(numbered), bool(starts) and len(names) == len(numbered) and opened == starts


def extract_check(result):
    reply = (result or {}).get("result")
    found = FENCE.findall(reply) if isinstance(reply, str) else []
    if not found or len(found[-1].encode("utf-8")) > MAX_CHECK_BYTES:
        return None
    try:
        check = json.loads(found[-1])
    except ValueError:
        return None
    return check if isinstance(check, list) else None


def valid_step(step):
    return (
        isinstance(step, dict)
        and set(step) <= {"tool", "arguments", "expect"}
        and step.get("tool") in VERBS
        and isinstance(step.get("arguments", {}), dict)
        and isinstance(step.get("expect", []), list)
        and all(isinstance(t, str) for t in step.get("expect", []))
    )


class Server:
    """The built server as a stdio child, every reply read under REPLY_BOUND; closed by kill and reap."""

    def __init__(self, binary):
        self.proc = subprocess.Popen([binary, "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.DEVNULL, text=True, encoding="utf-8", errors="replace")
        self.lines = queue.Queue()
        threading.Thread(target=self.pump, daemon=True).start()
        self.next_id = 0

    def pump(self):
        for line in self.proc.stdout:
            self.lines.put(line)
        self.lines.put(None)

    def send(self, frame):
        self.proc.stdin.write(json.dumps(frame) + "\n")
        self.proc.stdin.flush()

    def rpc(self, method, params):
        self.next_id += 1
        self.send({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params})
        while True:
            line = self.lines.get(timeout=REPLY_BOUND)
            if line is None:
                raise EOFError("the server closed its output")
            try:
                frame = json.loads(line)
            except ValueError:
                continue
            if isinstance(frame, dict) and frame.get("id") == self.next_id:
                return frame.get("result")

    def close(self):
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        self.proc.kill()
        self.proc.wait()


def replay(binary, steps):
    """Each step's (isError, answer text) on a fresh server, or None when the server failed to answer."""
    server = Server(binary)
    try:
        server.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                  "clientInfo": {"name": "cold-agent-replay", "version": "1"}})
        server.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        answers = []
        for step in steps:
            result = server.rpc("tools/call", {"name": step["tool"], "arguments": step.get("arguments", {})})
            if not isinstance(result, dict):
                return None
            answers.append((result.get("isError") is not False, text_of(result.get("content"))))
        return answers
    except (OSError, ValueError, EOFError, queue.Empty):
        return None
    finally:
        server.close()


def started_apps(check):
    started, apps = None, []
    for step in check:
        if step["tool"] == "start":
            app = step.get("arguments", {}).get("app")
            started = app if isinstance(app, str) and app in DONE else None
        elif step["tool"] == "stop":
            started = None
        apps.append(started)
    return apps


def judge_check(check, binary):
    """(check_passed, check_can_fail, replayed) for a parsed check."""
    if len(check) > MAX_CHECK_STEPS or not all(valid_step(step) for step in check):
        return False, False, False
    answers = replay(binary, check)
    apps = started_apps(check)
    passed = (
        answers is not None
        and all(not is_error and all(t in answer or t in screen_text(answer) for t in step.get("expect", []))
                for step, (is_error, answer) in zip(check, answers))
        and any(step["tool"] in ACTING for step in check)
        and any(step.get("expect") for step in check)
        and set(APPS) <= {app for app in apps if app is not None}
    )
    kept = [i for i, step in enumerate(check) if step["tool"] not in ACTING]
    ablated = replay(binary, [check[i] for i in kept])
    can_fail = False
    if ablated is not None:
        answer_of = dict(zip(kept, (answer for _, answer in ablated)))
        can_fail = all(
            any(t not in answer_of[i] and t not in screen_text(answer_of[i]) for i, step in enumerate(check)
                if apps[i] == app and step["tool"] == "snapshot" for t in step.get("expect", []))
            for app in APPS
        )
    return bool(passed), can_fail, True


def verdict(task, client_exit, root_name, binary):
    transcript = json_lines(TRANSCRIPT)
    init = next((r for r in transcript if r.get("type") == "system" and r.get("subtype") == "init"), None)
    result = next((r for r in reversed(transcript) if r.get("type") == "result"), None)
    uses = {}
    for record in transcript:
        if record.get("type") == "assistant":
            for block in blocks(record, "tool_use"):
                arguments = block.get("input")
                uses[block.get("id")] = (block.get("name"), arguments if isinstance(arguments, dict) else {})
    results = {}
    for record in transcript:
        if record.get("type") == "user":
            for block in blocks(record, "tool_result"):
                results[block.get("tool_use_id")] = block.get("is_error") is True
    server_calls, refused, errors, accepted, by_cause = span_counts()
    escher_uses = [i for i, (name, _) in uses.items() if isinstance(name, str) and name.startswith(PREFIX)]
    escher_errors = sum(1 for i in escher_uses if results.get(i))
    foreign = len(uses) - len(escher_uses)
    denials = result.get("permission_denials") if result else None
    denials = denials if isinstance(denials, list) else []
    check = extract_check(result)
    if check is not None:
        with open(CHECK, "w", encoding="utf-8", newline="\n") as f:
            json.dump(check, f, indent=2, ensure_ascii=False)
            f.write("\n")
        check_passed, check_can_fail, replayed = judge_check(check, binary)
    else:
        check_passed, check_can_fail, replayed = False, False, False
    check_steps = check if check is not None else []
    usage = (result or {}).get("usage") or {}
    succeeded = result is not None and result.get("subtype") == "success" and result.get("is_error") is False
    met = tasks_met(transcript, uses)
    wrong_calls = refused + errors + foreign + len(denials)
    recorded_sessions, recording_kept = recording(started_in_order(transcript, uses))
    v = {
        "task": task,
        "client_exit": client_exit,
        "isolated": isolated(init, root_name),
        "session_tools": init.get("tools") if init else None,
        "client_version": init.get("claude_code_version") if init else None,
        "model": init.get("model") if init else None,
        "tool_calls": len(uses),
        "server_tool_calls": server_calls,
        "refused_calls": refused,
        "error_calls": errors,
        "wrong_calls": wrong_calls,
        "wrong_call_bar_pct": WRONG_CALL_BAR_PCT,
        "transcript_errors": sum(1 for e in results.values() if e),
        "counts_agree": server_calls == len(escher_uses) and refused + errors == escher_errors,
        "spacer_calls": sum(1 for i in escher_uses if uses[i][1].get("id") == SPACER),
        "lint_calls": accepted["lint"],
        "screenshot_calls": accepted["screenshot"],
        "advance_calls": accepted["advance"],
        "graph_calls": accepted["graph"],
        "actions_calls": accepted["actions"],
        "layout_calls": accepted["layout"],
        "canvas_calls": accepted["canvas"],
        "drag_calls": accepted["drag"],
        "part_reads": part_reads(transcript, uses),
        "list_opens": list_opens(transcript, uses),
        "virtual_node_acts": virtual_node_acts(transcript, uses),
        "refused_by_cause": by_cause,
        "caused_by_kind": caused_by_kind(transcript, uses),
        "recorded_sessions": recorded_sessions,
        "recording_kept": recording_kept,
        "tasks_met": met,
        "check_steps": len(check_steps),
        "check_expects": sum(len(s["expect"]) for s in check_steps
                             if isinstance(s, dict) and isinstance(s.get("expect"), list)),
        "check_passed": check_passed,
        "check_can_fail": check_can_fail,
        "num_turns": (result or {}).get("num_turns"),
        "duration_ms": (result or {}).get("duration_ms"),
        "cost_usd": (result or {}).get("total_cost_usd"),
        "input_tokens": usage.get("input_tokens"),
        "output_tokens": usage.get("output_tokens"),
        "cache_read_input_tokens": usage.get("cache_read_input_tokens"),
        "cache_creation_input_tokens": usage.get("cache_creation_input_tokens"),
        "transcript_file": TRANSCRIPT,
    }
    reasons = []
    if client_exit != 0:
        reasons.append("client-exit")
    if not succeeded:
        reasons.append("no-result")
    if not v["isolated"]:
        reasons.append("not-isolated")
    if not v["counts_agree"]:
        reasons.append("counts-disagree")
    if v["tool_calls"] < 1:
        reasons.append("no-tool-call")
    if len(met) != len(APPS):
        reasons.append("task-unmet")
    if 0 in (v["lint_calls"], v["screenshot_calls"], v["advance_calls"], v["graph_calls"], v["actions_calls"],
             v["layout_calls"], v["canvas_calls"], v["drag_calls"], v["part_reads"], v["list_opens"],
             v["virtual_node_acts"]) or 0 in v["caused_by_kind"].values():
        reasons.append("capability-unused")
    if not recording_kept:
        reasons.append("recording-not-kept")
    if wrong_calls * 100 > WRONG_CALL_BAR_PCT * v["tool_calls"]:
        reasons.append("wrong-calls-over-bar")
    if check is None:
        reasons.append("no-check")
    else:
        if not check_passed:
            reasons.append("check-failed")
        if replayed and not check_can_fail:
            reasons.append("check-cannot-fail")
    v["outcome"] = "failed" if reasons else "passed"
    v["reasons"] = reasons
    return v


def main(verb, *args):
    if verb == "config":
        session, binary, server_log, record = args
        server = 'exec env RUST_LOG=info "$1" mcp --record "$3" 2>"$2"'
        config = {"mcpServers": {"escher": {"type": "stdio", "command": "sh",
                                            "args": ["-c", server, "sh", binary, server_log, record]}}}
        with open(os.path.join(session, "mcp.json"), "w", encoding="utf-8", newline="\n") as f:
            json.dump(config, f)
        return 0
    if verb == "run-start":
        emit({"event": "run.start", "ts": now(), "task": args[0]})
        return 0
    if verb == "run-end":
        task, client_exit, root_name, binary = args[0], int(args[1]), args[2], args[3]
        v = verdict(task, client_exit, root_name, binary)
        v["ts"] = now()
        with open(VERDICT, "w", encoding="utf-8", newline="\n") as f:
            json.dump(v, f, indent=2)
            f.write("\n")
        emit(dict({"event": "run.end"}, **v))
        return 0 if v["outcome"] == "passed" else 1
    if verb == "status":
        v = load_json(VERDICT)
        if not isinstance(v, dict):
            emit({"event": "status", "outcome": "none"}, append=False)
            return 3
        emit(dict({"event": "status"}, **v), append=False)
        return 0
    if verb == "cleanup":
        emit({"event": "cleanup", "outcome": "done"}, append=False)
        return 0
    return 2


sys.exit(main(*sys.argv[1:]))
PY

py() {
    python3 -c "$EVENTS_PY" "$@"
}

contains() {
    local item="$1" v
    shift
    for v in "$@"; do
        [[ "$v" == "$item" ]] && return 0
    done
    return 1
}

[[ $# -ge 1 ]] && contains "$1" "${VERBS[@]}" || usage
verb="$1"

case "$verb" in
run)
    [[ $# -eq 2 ]] && contains "$2" "${TASKS[@]}" || usage
    task="$2"
    for tool in claude python3; do
        if ! command -v "$tool" >/dev/null 2>&1; then
            echo "cold-agent: $tool is not on PATH" >&2
            exit 3
        fi
    done
    if [[ ! -f "$BINARY" || ! -x "$BINARY" ]]; then
        echo "cold-agent: $BINARY is not built — run \`cargo build --locked -p seven_guis --bin escher-session\` first" >&2
        exit 3
    fi
    root_name=$(basename "$(git rev-parse --show-toplevel 2>/dev/null || pwd)")
    rm -rf "$STATE_DIR"
    mkdir -p "$STATE_DIR"
    mkdir -m 700 "$STATE_DIR/record"
    : >"$STATE_DIR/events.jsonl"
    state="$PWD/$STATE_DIR"
    binary="$PWD/$BINARY"
    session=$(mktemp -d)
    trap 'rm -rf "$session"' EXIT
    py config "$session" "$binary" "$state/server.log" "$state/record"
    py run-start "$task"
    client_exit=0
    (
        cd "$session"
        timeout 600 claude -p "$STAND_PROMPT" --output-format stream-json --verbose --tools "" \
            --strict-mcp-config --mcp-config "$session/mcp.json" --allowedTools mcp__escher --setting-sources "" \
            --disable-slash-commands --no-session-persistence --model claude-opus-5-5 --max-budget-usd 3
    ) </dev/null >"$state/transcript.jsonl" 2>"$state/client.log" || client_exit=$?
    rm -rf "$session"
    py run-end "$task" "$client_exit" "$root_name" "$binary"
    ;;
status)
    [[ $# -eq 1 ]] || usage
    py status
    ;;
cleanup)
    [[ $# -eq 1 ]] || usage
    rm -rf "$STATE_DIR"
    py cleanup
    ;;
logs)
    [[ $# -eq 1 ]] || usage
    if [[ ! -f "$STATE_DIR/events.jsonl" ]]; then
        echo "cold-agent: no events — run \`$0 run stand\` first" >&2
        exit 3
    fi
    cat "$STATE_DIR/events.jsonl"
    ;;
esac

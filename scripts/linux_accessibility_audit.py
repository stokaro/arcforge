"""Record the interactive AT-SPI nodes of one window or application.

Each audit lists every interactive node with its role, name, actions and
states. A shown interactive node without a name, or a control without an
action, is a finding. Findings are recorded, not raised, so a replay can
continue and report all of them.
"""

import argparse
import json
import time

import pyatspi
from gi.repository import GLib


INTERACTIVE = {
    "push button", "button", "toggle button", "check box", "radio button", "combo box", "menu item",
    "check menu item", "radio menu item", "menu", "text", "entry", "password text", "table row",
    "table cell", "page tab", "list item", "tree item", "link", "slider", "spin button", "scroll bar",
}
# Containers recorded for their role and name, which need neither.
STRUCTURE = {"menu bar", "tool bar", "page tab list", "tree", "tree table", "table"}
# Roles a person operates by activating them; they need at least one action.
ACTIONABLE = INTERACTIVE - {"text", "entry", "password text", "table cell", "menu", "scroll bar"}
STATES = {
    "focusable": pyatspi.STATE_FOCUSABLE,
    "focused": pyatspi.STATE_FOCUSED,
    "selectable": pyatspi.STATE_SELECTABLE,
    "selected": pyatspi.STATE_SELECTED,
    "enabled": pyatspi.STATE_ENABLED,
    "sensitive": pyatspi.STATE_SENSITIVE,
    "checked": pyatspi.STATE_CHECKED,
    "expandable": pyatspi.STATE_EXPANDABLE,
    "expanded": pyatspi.STATE_EXPANDED,
    "editable": pyatspi.STATE_EDITABLE,
    "showing": pyatspi.STATE_SHOWING,
}


def _children(node):
    try:
        count = min(node.childCount, 400)
    except (RuntimeError, LookupError):
        return
    for index in range(count):
        try:
            child = node.getChildAtIndex(index)
        except (RuntimeError, LookupError):
            continue
        if child is not None:
            yield child


def _actions(node):
    try:
        action = node.queryAction()
    except (NotImplementedError, RuntimeError, LookupError):
        return []
    return [action.getName(index) for index in range(action.nActions)]


def set_attributes(node):
    """The node's place in its set, as the object attributes a screen reader reads."""
    try:
        pairs = dict(item.split(":", 1) for item in node.getAttributes() if ":" in item)
    except (NotImplementedError, RuntimeError, LookupError):
        pairs = {}
    return {key: pairs[key] for key in ("posinset", "setsize", "level") if key in pairs}


def describe(node):
    """One node as a screen reader sees it."""
    state = node.getState()
    return {
        "role": node.getRoleName(),
        "name": node.name or "",
        "description": node.description or "",
        "actions": _actions(node),
        "states": sorted(key for key, value in STATES.items() if state.contains(value)),
        **set_attributes(node),
    }


def audit(scope, root, *, max_depth=24):
    """The interactive nodes below root and the findings among them."""
    nodes, findings = [], []
    stack = [(root, 0, [])]
    while stack:
        node, depth, path = stack.pop()
        try:
            role = node.getRoleName()
            name = node.name or ""
            state = node.getState()
        except (RuntimeError, LookupError):
            continue
        if role in INTERACTIVE or role in STRUCTURE:
            try:
                description = node.description or ""
            except (RuntimeError, LookupError):
                description = ""
            record = {
                "role": role,
                "name": name,
                "description": description,
                "actions": _actions(node),
                "states": sorted(key for key, value in STATES.items() if state.contains(value)),
                "ancestors": path[-3:],
            }
            if role in ("table row", "tree item"):
                record["attributes"] = set_attributes(node)
            nodes.append(record)
            if role in INTERACTIVE and state.contains(pyatspi.STATE_SHOWING):
                if not name.strip() and not description.strip():
                    findings.append({"problem": "interactive node without a name", **record})
                if role in ACTIONABLE and not record["actions"]:
                    findings.append({"problem": "control without an action", **record})
        if depth < max_depth:
            label = f"{role}:{name}" if name else role
            for child in reversed(list(_children(node))):
                stack.append((child, depth + 1, path + [label]))
    interactive = sum(1 for node in nodes if node["role"] in INTERACTIVE)
    return {"scope": scope, "interactive_nodes": interactive, "findings": findings, "nodes": nodes}


def observe_archive_outline(pid, title):
    """Read the real archive selection without changing focus or selection."""
    deadline = time.monotonic() + 8
    outline = "tree table:Archive contents"
    report = None
    while time.monotonic() < deadline:
        try:
            for app in _children(pyatspi.Registry.getDesktop(0)):
                actual_pid = app.get_process_id()
                if actual_pid != pid:
                    continue
                for window in _children(app):
                    if window.name != title or window.getRoleName() != "frame":
                        continue
                    nodes = audit("restored archive workspace", window)["nodes"]
                    report = {
                        "observer": "AT-SPI2",
                        "process_id": actual_pid,
                        "window_title": window.name,
                        "lists": [
                            node for node in nodes
                            if node["role"] == "tree table" and node["name"] == "Archive contents"
                        ],
                        "selected_rows": [
                            node for node in nodes
                            if node["role"] == "table row"
                            and outline in node["ancestors"]
                            and "selected" in node["states"]
                        ],
                    }
                    if report["lists"] and report["selected_rows"]:
                        return report
        except (GLib.Error, LookupError, RuntimeError):
            pass
        time.sleep(0.1)
    if report is None:
        raise SystemExit(f"AT-SPI2 did not expose a frame named {title!r} for process {pid}.")
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=observe_archive_outline.__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("title")
    args = parser.parse_args()
    print(json.dumps(observe_archive_outline(args.pid, args.title)))

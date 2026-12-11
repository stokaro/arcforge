"""Record the interactive AT-SPI nodes of one window or application.

Each audit lists every interactive node with its role, name, actions and
states. A shown interactive node without a name, or a control without an
action, is a finding. Findings are recorded, not raised, so a replay can
continue and report all of them.
"""

import pyatspi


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

"""Headings expected by the native Linux menu, keyboard and context-menu replays."""


def menu_bar(desktops):
    """Return each expected access key and heading in menu bar order."""
    headings = [("f", "File"), ("e", "Edit"), ("v", "View"), ("g", "Go"), ("a", "Archive")]
    if "kde" in desktops.lower().split(":"):
        headings.append(("s", "Settings"))
    return [*headings, ("h", "Help")]


def go_round_trip(desktops):
    """From Go, cross the right edge to File and return by the same headings."""
    headings = [name for _, name in menu_bar(desktops)]
    path = headings[headings.index("Go"):] + ["File"]
    return ([("Right", name) for name in path[1:]]
            + [("Left", name) for name in reversed(path[:-1])])

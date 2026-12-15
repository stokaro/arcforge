"""Replay New Archive and password preview with Mozc in a nested GNOME session."""

from contextlib import suppress
from hashlib import sha256
import io
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time

from gi.repository import GLib
import pyatspi

from check_linux_archive_selection import ORIGIN_PROBE, pointer_position
from check_wayland_archive_go import keys, walk
from check_wayland_pane_replay import App, Desktop, center, ocr
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool


SECRET = "日本"  # Published synthetic credential for a disposable archive.
MARKER = "Password input method test file."
BUTTONS = {"push button", "button", "toggle button"}


def wait(description, predicate, timeout=16):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            if value := predicate():
                return value
        except (RuntimeError, LookupError, GLib.Error):
            # Portal and alert applications exit between accessibility polls.
            pass
        time.sleep(0.10)
    raise AssertionError(f"Timed out waiting for {description}")


def active(node, state):
    return node.getState().contains(state)


def name(node):
    return (node.name or "").rstrip(".…").casefold()


def text(node):
    try:
        return node.queryText().getText(0, -1)
    except NotImplementedError:
        return ""


def action(node):
    actions = node.queryAction()
    click = next((index for index in range(actions.nActions)
                  if actions.getName(index).casefold() in {"click", "press", "activate"}), None)
    assert click is not None and actions.doAction(click), node.name


def app_name(root):
    return (root.name or "").casefold()


def password_fields(root):
    fields = []
    for node in walk(root):
        if not active(node, pyatspi.STATE_SHOWING) or not active(node, pyatspi.STATE_EDITABLE):
            continue
        if node.getRoleName() in {"password text", "entry", "text"}:
            fields.append(node)
    return fields


def peek_icon_points(pixels, suggest):
    right = suggest["x"] + suggest["w"]
    left, top, bottom = right - 19, suggest["y"] - 185, suggest["y"] - 20
    spans = []
    for y in range(top, bottom):
        xs = [x for x in range(left, right + 19) if pixels[x, y] < 136]
        if len(xs) < 3:
            continue
        if spans and y == spans[-1][-1][0] + 1:
            spans[-1].append((y, xs))
        else:
            spans.append([(y, xs)])
    points = []
    for span in spans:
        if not 6 <= len(span) <= 17:
            continue
        xs = [x for _, row in span for x in row]
        if 9 <= max(xs) - min(xs) + 1 <= 23:
            points.append(((min(xs) + max(xs)) // 2, (span[0][0] + span[-1][0]) // 2))
    assert len(points) == 2 and abs(points[0][0] - points[1][0]) <= 3, (
        f"Expected two aligned peek icons in the dialog, found {points}")
    return points


def has_preedit_underline(pixels, field_left, field_center_y):
    # The GNOME fixture has a 1× GTK text box. The solid preedit underline
    # spans adjacent glyphs below the baseline, unlike their normal strokes.
    for y in range(field_center_y + 3, field_center_y + 11):
        run = 0
        for x in range(field_left, field_left + 120):
            run = run + 1 if pixels[x, y] < 136 else 0
            if run >= 17:
                return True
    return False


def replay(application, output, source):
    assert os.environ.get("ARCFORGE_REPLAY_SESSION") == "gnome"
    assert os.environ.get("WAYLAND_DISPLAY") and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    output.mkdir()
    target = output / "Locked.rar"
    # This is an isolated hosted desktop. Use the native Home shortcut so
    # GTK can select the file by its row without any location-entry shortcut.
    selected_file = Path.home() / "readme.txt"
    original_input = (MARKER + "\n").encode()
    created_input = False
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    report = {"status": "incomplete", "stage": "open new archive", "platform": platform.platform(),
              "product_commit": source, "driver_commit": os.environ.get("GITHUB_SHA"),
              "gtk_helper_commit": os.environ.get("ARCFORGE_GTK_HELPER_COMMIT", source),
              "frames": [], "visual_composition_review": "pending", "display_scale": desktop.scale,
              "peek_activation": []}
    app = None
    visible_field_origin = None

    def frame(label):
        desktop.frame().save(output / f"{label}.png")
        report["frames"].append(label)

    def shown(root):
        return (node for node in walk(root) if active(node, pyatspi.STATE_SHOWING))

    def native():
        return (node for root in accessibility if root.get_process_id() != app.process.pid for node in shown(root))

    def workspace():
        return (node for root in accessibility if root.get_process_id() == app.process.pid for node in shown(root))

    def gtk_helper(root):
        try:
            executable = Path(os.readlink(f"/proc/{root.get_process_id()}/exe"))
        except (FileNotFoundError, PermissionError, ProcessLookupError):
            return False
        return executable == application.with_name("arcforge-alert-gtk")

    def button(nodes, labels, enabled=True):
        return next((node for node in nodes if node.getRoleName() in BUTTONS and name(node) in labels
                     and (not enabled or active(node, pyatspi.STATE_SENSITIVE))), None)

    def choose(*labels):
        expected = {label.casefold() for label in labels}
        action(wait(f"native {labels} button", lambda: button(native(), expected)))

    def dialog(count):
        for root in accessibility:
            if not gtk_helper(root):
                continue
            fields = password_fields(root)
            if len(fields) == count:
                return root, fields
        return None

    def field(index=0):
        match = dialog(2)
        return match[1][index] if match else None

    def focused_field(index=0):
        current = field(index)
        return current if current and active(current, pyatspi.STATE_FOCUSED) else None

    def focus(index=0):
        current = wait(f"password field {index + 1}", lambda: field(index))
        if not active(current, pyatspi.STATE_FOCUSED):
            assert current.queryComponent().grabFocus(), "Could not focus the native GTK password field"
        return wait(f"focused native password field {index + 1}", lambda: focused_field(index))

    def field_text():
        # The GTK accessibility role protects the field even when its value
        # is deliberately shown. Read only the rendered synthetic fixture.
        assert visible_field_origin is not None, "The synthetic password is still hidden"
        x, y = visible_field_origin
        rendered = desktop.frame().crop((x - 335, y - 9, x - 215, y + 11)).resize((480, 80))
        buffer = io.BytesIO()
        rendered.save(buffer, "PNG")
        recognized = subprocess.run(
            ["tesseract", "stdin", "stdout", "-l", "jpn+eng", "--psm", "7"],
            input=buffer.getvalue(), capture_output=True, check=True, timeout=8,
        )
        return "".join(char for char in recognized.stdout.decode() if char.isalnum())

    def marked_text_visible():
        assert visible_field_origin is not None, "The synthetic password is still hidden"
        x, y = visible_field_origin
        return has_preedit_underline(desktop.frame().convert("L").load(), x - 335, y)

    def click_visible_peek_icon():
        # This GTK version does not expose the peek glyphs as buttons. Use
        # the rendered Suggest label to locate the two eye glyphs in the
        # right-hand edge of the password fields on the composed desktop.
        image = desktop.frame()
        words = [word for word in ocr(image) if word["text"].casefold() == "suggest"]
        assert len(words) == 1, f"Expected one visible Suggest label, found {len(words)}"
        x, y = peek_icon_points(image.convert("L").load(), words[0])[0]
        desktop.click((x, y))
        report["peek_activation"].append("pointer on native icon")
        return x, y

    def toggle(show):
        nonlocal visible_field_origin
        wait("native password prompt", lambda: dialog(2))
        x, y = click_visible_peek_icon()
        # GTK keeps the password-text AT-SPI role even with the value visibly
        # revealed. The hovered icon's inverse action proves its actual state.
        expected = "hide text" if show else "show text"

        def peek_tooltip():
            region = (x - 45, y + 23, x + 47, y + 56)
            tooltip = desktop.frame().crop(region).resize((230, 82))
            words = ocr(tooltip, psm="7")
            return expected in " ".join(word["text"].casefold() for word in words)

        wait(f"the native {expected} tooltip after toggling", peek_tooltip, timeout=7)
        visible_field_origin = (x, y) if show else None
        frame("peek-revealed" if show and "peek-revealed" not in report["frames"] else
              f"peek-{'revealed' if show else 'hidden'}-{len(report['peek_activation'])}")
        desktop.move((1430, 890))

    def type_keys(*letters):
        xdotool("key", "--delay", "120", *letters)

    def ime():
        command = subprocess.run(["ibus", "engine"], capture_output=True, text=True, timeout=5)
        return command.stdout.strip()

    def convert(prefix):
        # The first Space converts the Mozc reading. Check the visible value
        # before Return, so a later valid paste cannot hide a bad conversion.
        focus()
        type_keys("n", "i", "h", "o", "n", "n")
        for _ in range(5):
            keys("space")
            time.sleep(0.35)
            if field_text() == prefix + SECRET and marked_text_visible():
                return
        raise AssertionError("Mozc did not offer the synthetic Japanese candidate")

    def open_picker_window():
        return next((node for root in accessibility if app_name(root) == "xdg-desktop-portal-gtk"
                     for node in shown(root) if node.getRoleName() in {"file chooser", "dialog", "frame"}
                     and name(node) == "choose files for new archive"), None)

    def choose_synthetic_input():
        wait("the active native GTK file chooser", lambda: (window := open_picker_window())
             and (active(window, pyatspi.STATE_ACTIVE)
                  or any(active(child, pyatspi.STATE_FOCUSED) for child in shown(window))))

        def find_word(label, region):
            return next((word for word in ocr(desktop.frame(), region=region)
                         if word["text"].casefold() == label), None)

        # This hosted Wayland session is fixed at 1440 × 900. The native
        # chooser's places sidebar sits in the leftmost quarter of the window.
        home = wait("the Home shortcut in the native chooser",
                    lambda: find_word("home", (100, 65, 280, 390)))
        desktop.click(center(home))
        file_row = wait("the synthetic input row in the native Home folder",
                        lambda: find_word(selected_file.name, (274, 95, 925, 830)))
        desktop.click(center(file_row))

        def selected_open():
            window = open_picker_window()
            if window is None:
                return None
            row = next((node for node in shown(window) if name(node) == selected_file.name), None)
            if row is not None and (active(row, pyatspi.STATE_SELECTED)
                                    or active(row.parent, pyatspi.STATE_SELECTED)):
                return button(shown(window), {"open", "choose", "add"})
            # Some portal versions expose the cell but omit the selected state.
            # The stock light chooser paints an opaque blue selected row.
            sample = (file_row["x"] + file_row["w"] + 25, center(file_row)[1])
            red, green, blue = desktop.frame().getpixel(sample)
            if blue > red + 55 and green > red + 25:
                return button(shown(window), {"open", "choose", "add"})
            return None

        opened = wait("the selected synthetic file and enabled native Open", selected_open)
        report["input_selection"] = "Home shortcut, selected readme.txt row, native Open"
        action(opened)

    def save_location(path):
        def focused_entry():
            for root in accessibility:
                if app_name(root) != "xdg-desktop-portal-gtk" and not gtk_helper(root):
                    continue
                for node in shown(root):
                    if (node.getRoleName() in {"entry", "text"}
                            and active(node, pyatspi.STATE_EDITABLE)
                            and active(node, pyatspi.STATE_FOCUSED)):
                        return node
            return None

        wait("the focused Name field in the GTK Save picker", lambda: (field := focused_entry())
             is not None and text(field).endswith((".zip", ".rar")))
        keys("ctrl+a")
        xdotool("type", "--clearmodifiers", "--delay", "12", str(path))
        wait("the exact path in the native GTK Save picker", lambda: (field := focused_entry())
             is not None and text(field) == str(path))
        keys("Return")

    def status(needle):
        return next((node for node in workspace() if needle in (node.name or "")), None)

    def put_on_clipboard(value):
        subprocess.run(["wl-copy", "--", value], check=True, timeout=6)

    def paste_secret():
        put_on_clipboard(SECRET)
        keys("ctrl+v")

    try:
        with selected_file.open("xb") as fixture:
            created_input = True
            fixture.write(original_input)
        app = App(application, output / "create", desktop)
        wait("ArcForge keyboard focus", lambda: any(window.get("keyboard_focus") for window in window_state(app.trace).values()))
        # Change the active layout with the same keys as the normal user. Keep
        # it in the XKB layout for typing chooser paths.
        start_engine = ime()
        report["engine_before_creation"] = start_engine
        if start_engine == "mozc-jp":
            keys("Super_L+space")
            wait("the US layout before chooser paths", lambda: ime().startswith("xkb:us:"))
        keys("ctrl+n")
        choose("Add Files")
        report["stage"] = "choose the synthetic input in the portal"
        choose_synthetic_input()
        choose("Review Contents")
        report["stage"] = "set the RAR format in the native save dialog"
        choose("Choose Destination")
        wait("GTK Save picker", lambda: button(native(), {"save"}, enabled=False))
        save_location(target)
        if not button(native(), {"options"}):
            time.sleep(0.5)
            if button(native(), {"save"}):
                choose("Save")
        next_step = wait("RAR format choice or creation options", lambda: button(native(), {"rar 5", "options"}))
        if name(next_step) == "rar 5":
            action(next_step)
            choose("Normal")
            choose("Not Solid")
        report["stage"] = "enable encryption in the RAR review"
        choose("Options")
        choose("Password")
        choose("Encrypt Files")
        report["stage"] = "native GTK hidden password"
        _, fields = wait("two native GTK password fields", lambda: dialog(2))
        assert all(node.getRoleName() == "password text" for node in fields)
        assert not button(native(), {"ok"}) and not target.exists()
        focus()
        report["engine_before_hidden_shortcut"] = ime()
        keys("Super_L+space")
        time.sleep(0.7)
        report["engine_in_hidden_field"] = ime()
        type_keys("a", "b", "c")
        frame("01-hidden")
        # GNOME may decline the input source change for a secure field. Read
        # the result only once the real peek control has revealed it.
        toggle(True)
        focus()
        wait("three ASCII characters after revealing the field", lambda: field_text() == "abc")
        report["hidden_input_after_reveal"] = "abc"
        keys("ctrl+a", "BackSpace")
        wait("empty revealed field", lambda: field_text() == "")

        report["stage"] = "visible Japanese candidate and Return"
        if ime() != "mozc-jp":
            keys("Super_L+space")
        wait("Mozc after the shortcut in the revealed field", lambda: ime() == "mozc-jp")
        report["engine_in_revealed_field"] = ime()
        convert("")
        frame("02-candidate")
        observed = []
        for attempt in range(1, 4):
            keys("Return")
            time.sleep(0.55)
            assert dialog(2), "Return dismissed the new-password prompt during composition"
            observed.append(field_text())
            frame(f"03-return-{attempt}")
            if observed[-1] == SECRET and not marked_text_visible():
                break
        assert observed[-1] == SECRET and not marked_text_visible(), f"Mozc did not commit Japan: {observed!r}"
        report["returns_until_preedit_cleared"] = len(observed)
        type_keys("n", "i", "h", "o", "n", "n")
        wait("marked text before Escape", marked_text_visible)
        frame("04-before-escape")
        keys("Escape")
        wait("Escape cleared preedit and preserved the committed word",
             lambda: field_text() == SECRET and not marked_text_visible())
        frame("04-after-escape")

        report["stage"] = "toggle the native peek icon during composition"
        type_keys("n", "i", "h", "o", "n", "n")
        wait("marked text before hiding the password", marked_text_visible)
        frame("05-before-hide")
        toggle(False)
        frame("05-hidden-during-composition")
        toggle(True)
        after_toggle = field_text()
        assert after_toggle in {SECRET, SECRET + SECRET, SECRET + "にほん"}, after_toggle
        assert not marked_text_visible(), "The pending word survived as preedit after hiding"
        report["revealed_after_pending_word"] = after_toggle
        frame("05-revealed-after-composition")

        report["stage"] = "restore the protected input state after revealing"
        toggle(False)
        focus()
        keys("Super_L+space")
        time.sleep(0.7)
        report["engine_after_rehide"] = ime()
        assert report["engine_after_rehide"].startswith("xkb:us:"), report["engine_after_rehide"]
        keys("End")
        type_keys("a", "b", "c")
        frame("05-rehidden-ascii")
        toggle(True)
        wait("ASCII after re-hiding with the earlier text preserved",
             lambda: field_text() == after_toggle + "abc")
        focus()
        keys("ctrl+a")
        paste_secret()
        wait("the first field containing only the synthetic password", lambda: field_text() == SECRET)
        assert not button(native(), {"ok"}), "OK enabled before confirmation"
        focus(1)
        paste_secret()
        wait("matching-password hint and available OK", lambda: button(native(), {"ok"})
             and any(name(node) == "the passwords match" for node in native()))
        frame("06-passwords-match")
        choose("OK")

        report["stage"] = "write and verify encrypted RAR"
        write_button = wait("Create Archive or Choose Destination in the reviewed RAR",
                            lambda: button(native(), {"create archive", "choose destination"}))
        use_picker = name(write_button) == "choose destination"
        action(write_button)
        if use_picker:
            wait("the second GTK Save picker", lambda: button(native(), {"save"}, enabled=False))
            save_location(target)
            time.sleep(0.5)
            if button(native(), {"save"}):
                choose("Save")
        wait("the created RAR and its UI status", lambda: target.is_file() and status("Created Locked.rar"), timeout=35)
        frame("07-created")
        subprocess.run([application.with_name("arcforge-cli"), "test", "--password-stdin", "--", target],
                       input=SECRET + "\n", text=True, check=True, timeout=15)
        original_archive = sha256(target.read_bytes()).hexdigest()
        app.close()
        app = None

        report["stage"] = "reopen and unlock the real preview"
        app = App(application, output / "reopen", desktop, target)
        def focused_surface():
            return next((state["surface"] for title, state in window_state(app.trace).items()
                         if target.name in title and state.get("surface") and state.get("keyboard_focus")), None)

        surface = wait("opened archive's focused Wayland surface", focused_surface)
        point = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(screen - local for screen, local in zip(ORIGIN_PROBE, point))

        def click(control):
            bounds = control.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
            center = bounds.x + bounds.width // 2, bounds.y + bounds.height // 2
            screen = tuple(offset + value for offset, value in zip(origin, center))
            assert all(abs(wanted - actual) <= 1 for wanted, actual in
                       zip(center, pointer_position(desktop, app, surface, screen)))
            xdotool("click", "1")

        row = wait("readme row in the reopened RAR", lambda: next(
            (node for node in workspace() if node.getRoleName() == "table row"
             and (node.name or "").split(", ", 1)[0] == selected_file.name), None))
        click(row)
        click(wait("Enter Password button in the real preview", lambda: button(workspace(), {"enter password"})))
        _, fields = wait("one secure GTK field to unlock the preview", lambda: dialog(1))
        assert fields[0].getRoleName() == "password text"
        if not active(fields[0], pyatspi.STATE_FOCUSED):
            assert fields[0].queryComponent().grabFocus()
        paste_secret()
        choose("OK", "Unlock")
        wait("the original file contents in the unlocked preview", lambda: status(MARKER) or any(
            node.getRoleName() in {"entry", "text"} and MARKER in text(node) for node in workspace()))
        frame("08-unlocked-preview")
        assert selected_file.read_bytes() == original_input
        assert sha256(target.read_bytes()).hexdigest() == original_archive
        report.update(status="captured", unchanged_input_and_archive=True)
        report.pop("stage")
    except Exception as error:
        report["error"] = str(error)
        with suppress(Exception):
            frame("failure")
        with suppress(Exception):
            report["native_control_inventory"] = [
                [app_name(root), node.getRoleName(), node.name] for root in accessibility
                if app_name(root) != "arcforge" for node in shown(root)
                if node.getRoleName() in BUTTONS | {"dialog", "frame", "password text"}
            ][:100]
        raise
    finally:
        if app is not None:
            app.close()
        if created_input:
            selected_file.unlink(missing_ok=True)
        with suppress(OSError, subprocess.SubprocessError):
            subprocess.run(["wl-copy", "--clear"], timeout=3, check=False)
        (output / "password-ime.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])

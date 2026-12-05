"""Exercise the Linux column menu on nested GNOME Wayland with keyboard input and AT-SPI readback."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

import pyatspi
from gi.repository import GLib

from check_wayland_window_captions import window_state


def shell(*args):
    return subprocess.check_output(args, text=True, timeout=15).strip()


def xdotool(*args):
    return shell('xdotool', *args)


def walk(node):
    yield node
    try:
        children = list(node)
    except GLib.Error as error:
        if "no longer exists" not in str(error):
            raise
        return
    for child in children:
        yield from walk(child)


def wait(description, condition, timeout=10):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = condition()
        if value:
            return value
        time.sleep(0.1)
    raise AssertionError(f'Timed out waiting for {description}')


def find(root, name, role=None, state=pyatspi.STATE_SHOWING):
    for node in walk(root):
        try:
            if node.name == name and (role is None or node.getRoleName() == role) and node.getState().contains(state):
                return node
        except GLib.Error as error:
            if "no longer exists" not in str(error):
                raise
    return None


def window_rect(node):
    rect = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
    return [rect.x, rect.y, rect.width, rect.height]


def candidate_menu(root):
    return find(root, 'Auto Size Columns')


def focused_header(root):
    return find(root, 'Name', state=pyatspi.STATE_FOCUSED)


def position_over_file(node, heading):
    _, y, _, height = window_rect(node)
    x, _, width, _ = window_rect(heading)
    point = [x + min(width // 3, 120), y + height // 2]
    # 900 × 660 centered client, 1440 × 900 GNOME output and header inset.
    xdotool('mousemove', str(269 + point[0]), str(124 + point[1]))
    return point


def snapshot(path):
    shell('import', '-window', 'root', str(path))


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser()
    for key in ('binary', 'archive', 'output'):
        parser.add_argument(key, type=Path)
    parser.add_argument('source')
    parser.add_argument('appearance', choices=('light', 'dark'))
    parser.add_argument('expected', choices=('row-menu', 'column-menu'))
    args = parser.parse_args()
    original = digest(args.archive)
    args.output.mkdir(parents=True)
    portable = args.output / 'portable'
    portable.mkdir()
    configuration = {'appearance': args.appearance, 'window': {'width': 900, 'height': 660},
                     'pane_sizes': {'favorites': 220, 'inspector': 360}}
    (portable / 'settings.json').write_text(json.dumps(configuration))
    report = {'source': args.source, 'appearance': args.appearance, 'expected': args.expected,
              'client_points': [900, 660], 'app_zoom': 2.4, 'passed': False, 'fixture_sha256': original}
    assert os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted'
    assert os.environ.get('WAYLAND_DISPLAY') == 'arcforge-test'
    env = {**os.environ, 'ARCFORGE_PORTABLE_HOME': str(portable), 'WAYLAND_DEBUG': 'client'}
    env.pop('DISPLAY')
    title = f'{args.archive.name} — ArcForge'
    trace = args.output / 'wayland-client.log'
    with trace.open('wb') as log:
        application = subprocess.Popen([args.binary, args.archive], env=env, stdout=log, stderr=subprocess.STDOUT)
        desktop = pyatspi.Registry.getDesktop(0)
        try:
            def native_window():
                return window_state(trace).get(title)

            wait('the mapped ArcForge workspace', native_window)
            if not native_window()['keyboard_focus']:
                xdotool('mousemove', '720', '130', 'click', '1')
                report['selected_workspace_preview'] = True
            report['wayland_focus_before'] = wait('Wayland keyboard focus', lambda: native_window() if native_window()['keyboard_focus'] else None)
            root = wait('ArcForge accessibility tree', lambda: next((app for app in desktop if find(app, 'Name')), None))
            xdotool('key', '--clearmodifiers', '--repeat', '14', '--delay', '100', 'ctrl+equal')
            heading = wait('scaled Name header', lambda: next((node for node in walk(root) if node.name == 'Name' and window_rect(node)[3] >= 55), None))
            report['header_before'] = window_rect(heading)
            report['header_role'] = heading.getRoleName()
            entry = wait('Guide.txt row', lambda: find(root, 'Guide.txt'))
            report['pointer'] = position_over_file(entry, heading)
            xdotool('key', '--clearmodifiers', 'ctrl+a')
            wait('selected Guide.txt', lambda: find(root, 'Guide.txt', state=pyatspi.STATE_SELECTED))
            for tabs in range(1, 41):
                xdotool('key', '--clearmodifiers', 'Tab')
                time.sleep(0.08)
                if focused_header(root):
                    report['tabs_to_header'] = tabs
                    break
            else:
                raise AssertionError('Tab did not reach the Name header')
            snapshot(args.output / '01-focused-header.png')

            xdotool('key', '--clearmodifiers', 'shift+F10')
            if args.expected == 'row-menu':
                wait('the incorrect selected-file menu', lambda: find(root, 'Open in Default App'))
                assert not candidate_menu(root), 'Baseline unexpectedly exposes the column menu'
                report['observed'] = 'row-menu'
                snapshot(args.output / '02-row-menu.png')
            else:
                wait('column options', lambda: candidate_menu(root))
                assert not find(root, 'Delete Selected'), 'The row action leaked into column options'
                report['observed'] = 'column-menu'
                snapshot(args.output / '02-column-menu.png')
                xdotool('key', '--clearmodifiers', 'Escape')
                wait('focus returned to the Name header', lambda: not candidate_menu(root) and focused_header(root))
                xdotool('key', '--clearmodifiers', 'Menu')
                wait('column options from the Menu key', lambda: candidate_menu(root))
                xdotool('key', '--clearmodifiers', 'Up')
                wait('last column option Method visible', lambda: find(root, 'Method', 'menu item'))
                assert not find(root, 'Method', heading.getRoleName()), 'Method was already enabled'
                snapshot(args.output / '03-last-column-option.png')
                xdotool('key', '--clearmodifiers', 'Return')
                wait('column menu dismissed', lambda: not candidate_menu(root) and focused_header(root))
                xdotool('key', '--clearmodifiers', 'Menu')
                wait('column menu reopened', lambda: candidate_menu(root))
                xdotool('key', '--clearmodifiers', 'Up')
                wait('Method is checked', lambda: find(root, 'Method', state=pyatspi.STATE_CHECKED))
                preferences = json.loads((portable / 'settings.json').read_text())
                report['archive_columns'] = preferences['archive_columns']
                assert report['archive_columns'] == 8239, 'Keyboard must enable only Method'
                report['method_enabled'] = True
                xdotool('key', '--clearmodifiers', 'Escape')
                wait('focus returned after toggling Method', lambda: not candidate_menu(root) and focused_header(root))
            assert find(root, 'Guide.txt', state=pyatspi.STATE_SELECTED), 'The selected file changed'
            assert native_window()['keyboard_focus'], 'The native workspace lost keyboard focus'
            report['selection_retained'] = True
            report['passed'] = True
        except BaseException:
            report['accessibility_names'] = sorted({node.name for node in walk(desktop) if node.name})
            snapshot(args.output / '00-failure.png')
            raise
        finally:
            report['archive_unchanged'] = digest(args.archive) == original
            (args.output / 'replay.json').write_text(json.dumps(report, indent=2) + '\n')
            if application.poll() is None:
                try:
                    xdotool('key', '--clearmodifiers', 'Escape', 'alt+F4')
                    application.wait(timeout=5)
                except (subprocess.SubprocessError, OSError):
                    pass
    assert report['archive_unchanged']


if __name__ == '__main__':
    main()

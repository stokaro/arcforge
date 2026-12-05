"""Exercise the compact Inspector on GNOME Wayland using real keys and AT-SPI."""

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


def inspector_row(root, stacked):
    label = find(root, 'Entries')
    value = find(root, '3')
    if not label or not value:
        return None
    name = window_rect(label)
    count = window_rect(value)
    if stacked:
        matches = abs(name[0] - count[0]) <= 3 and name[1] + name[3] <= count[1] + 1
    else:
        matches = abs(name[1] - count[1]) <= 3 and count[0] > name[0] + name[2]
    return {'label': name, 'value': count} if matches else None


def snapshot(path):
    shell('import', '-window', 'root', str(path))


def capture_scrolled_properties(root, output):
    # The 900 × 660 client is centered in this 1440 × 900 nested
    # output. Mutter forwards the thumb drag to the Wayland client.
    xdotool('mousemove', '1166', '504')
    time.sleep(0.20)
    xdotool('mousedown', '1')
    observed = {}
    y = 504
    try:
        for name, file_name, maximum_y in [('Entries', '02-compact-overview.png', 481),
                                          ('Compressed', '03-compact-compressed.png', 414)]:
            while y < 686:
                node = find(root, name)
                if node:
                    bounds = window_rect(node)
                    if 355 <= bounds[1] <= maximum_y:
                        observed[name] = bounds
                        snapshot(output / file_name)
                        break
                y += 3
                xdotool('mousemove', '1166', str(y))
                time.sleep(0.12)
            else:
                raise AssertionError(f'Could not drag {name!r} into the Inspector viewport')
    finally:
        xdotool('mouseup', '1')
    return observed


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser()
    for key in ('binary', 'archive', 'output'):
        parser.add_argument(key, type=Path)
    parser.add_argument('source')
    parser.add_argument('appearance', choices=('light', 'dark'))
    args = parser.parse_args()
    original = digest(args.archive)
    args.output.mkdir(parents=True)
    portable = args.output / 'portable'
    portable.mkdir()
    configuration = {'appearance': args.appearance, 'window': {'width': 900, 'height': 660},
                     'pane_sizes': {'favorites': 220, 'inspector': 360}}
    (portable / 'settings.json').write_text(json.dumps(configuration))
    report = {'source': args.source, 'appearance': args.appearance,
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
            overview = lambda: find(root, 'Archive info')
            normal = wait('normal archive overview', overview)
            report['normal_overview_bounds'] = window_rect(normal)
            report['normal_entries_row'] = wait('side-by-side Entries and count', lambda: inspector_row(root, False))
            xdotool('mousemove', '1280', '510')
            snapshot(args.output / '01-overview.png')
            xdotool('key', '--clearmodifiers', '--repeat', '14', '--delay', '100', 'ctrl+equal')
            heading = wait('scaled Name header', lambda: next((node for node in walk(root) if node.name == 'Name' and window_rect(node)[3] >= 55), None))
            report['table_header'] = window_rect(heading)
            report['compact_overview_bounds'] = window_rect(wait('compact archive overview', overview))
            report['stacked_entries_row'] = wait('Entries above the count', lambda: inspector_row(root, True))
            report['revealed_properties'] = capture_scrolled_properties(root, args.output)
            xdotool('mousemove', '1280', '510')
            xdotool('key', '--clearmodifiers', '--repeat', '14', '--delay', '100', 'ctrl+minus')
            wait('normal table heading', lambda: next((node for node in walk(root) if node.name == 'Name' and 0 < window_rect(node)[3] < 32), None))
            assert native_window()['keyboard_focus'], 'The native workspace lost keyboard focus'
            report['restored_entries_row'] = wait('restored side-by-side Entries and count', lambda: inspector_row(root, False))
            snapshot(args.output / '04-restored-overview.png')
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

"""Verify replacement archive scroll with XTEST and a real Linux file chooser."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import time
import zipfile

from check_wayland_archive_close import Observation, active_helper, click, keys


def archive(path, prefix):
    with zipfile.ZipFile(path, 'x') as fixture:
        for number in range(120):
            info = zipfile.ZipInfo(f'{prefix}-{number:03d}.txt', (2026, 1, 15, 10, 30, 0))
            fixture.writestr(info, b'ArcForge synthetic outline fixture.\n')
    return hashlib.sha256(path.read_bytes()).digest()


def xdotool(*args, stderr=None):
    return subprocess.check_output(['xdotool', *args], text=True, timeout=7, stderr=stderr).strip()


def active_window():
    """Sample focus inside a bounded wait. Openbox can clear it between windows."""
    try:
        window = xdotool('getactivewindow', stderr=subprocess.PIPE)
    except subprocess.CalledProcessError as error:
        if error.returncode == 1 and 'XGetWindowProperty[_NET_ACTIVE_WINDOW] failed (code=1)' in (error.stderr or ''):
            return None
        raise
    return None if window == '0' else window


def active_dialog(owner, *, pid=None, title=None):
    active = active_window()
    if not active or active == owner:
        return None
    try:
        properties = subprocess.check_output(
            ['xprop', '-id', active, '-notype', 'WM_TRANSIENT_FOR', '_NET_WM_WINDOW_TYPE'],
            text=True, timeout=5, stderr=subprocess.PIPE,
        ).splitlines()
        if (f'WM_TRANSIENT_FOR: window id # {int(owner):#x}' not in properties
                or '_NET_WM_WINDOW_TYPE = _NET_WM_WINDOW_TYPE_DIALOG' not in properties):
            return None
        if pid is not None and xdotool('getwindowpid', active, stderr=subprocess.PIPE) != str(pid):
            return None
        if title is not None and xdotool('getwindowname', active, stderr=subprocess.PIPE) != title:
            return None
    except subprocess.CalledProcessError as error:
        # The previous window disappeared before we could query its properties.
        if error.returncode == 1 and 'BadWindow' in (error.stderr or ''):
            return None
        raise
    return active if active_window() == active else None


def await_chooser(app, owner):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        helper = active_helper(app, 'arcforge-alert-gtk')
        if helper and (dialog := active_dialog(owner, pid=helper)):
            return dialog
        time.sleep(0.1)
    raise AssertionError('The owned GTK Open dialog never gained focus')


def run(options):
    output = options.output.resolve()
    output.mkdir()
    settings = output / 'portable'
    settings.mkdir()
    (settings / 'settings.json').write_text(json.dumps({
        'appearance': 'light', 'window': {'width': 1140, 'height': 720},
        'pane_sizes': {'favorites': 180, 'inspector': 300},
    }) + '\n')
    fixtures = output / 'fixtures'
    fixtures.mkdir()
    first = fixtures / 'Original.zip'
    second = fixtures / 'Second.zip'
    hashes = [archive(first, 'Original'), archive(second, 'Replacement')]
    report = {'status': 'failed', 'source_commit': options.source, 'platform': platform.platform(),
              'input': 'XTEST pointer, wheel and keyboard', 'capture': 'composed X11 root window', 'frames': []}
    env = {**os.environ, 'ARCFORGE_PORTABLE_HOME': str(settings), 'WINIT_UNIX_BACKEND': 'x11'}
    env.pop('WAYLAND_DISPLAY', None)
    with (output / 'app.log').open('wb') as log:
        app = subprocess.Popen([options.application, first], env=env, stdout=log, stderr=subprocess.STDOUT)
        screen = Observation(app, output, report)
        try:
            initial = screen.wait('top of original', ('original-000.txt',))
            owner = xdotool('getactivewindow')
            assert xdotool('getwindowpid', owner) == str(app.pid), 'ArcForge does not own the active window'
            assert 'Original.zip' in xdotool('getwindowname', owner)
            x, y = screen.label('original000.txt', initial, (200, 125, 1400, 550))
            xdotool('mousemove', str(x), str(y), 'click', '--repeat', '55', '--delay', '30', '5')
            xdotool('mousemove', '790', '137')
            screen.wait('01-scrolled-original', ('original-119',), ('original-000',), capture=True)
            keys('ctrl+o')
            await_chooser(app, owner)
            keys('Escape')
            screen.wait('02-canceled-open-keeps-position', ('original-119',), ('original-000',), capture=True)
            assert xdotool('getactivewindow') == owner, 'Cancellation did not restore the Archive window'
            keys('ctrl+o')
            dialog = await_chooser(app, owner)
            assert xdotool('getwindowname', dialog).casefold() == 'open archive'
            files = screen.wait('choose the replacement file', ('second.zip',))
            assert xdotool('getactivewindow') == dialog, 'Open lost focus before choosing the file'
            click(screen.label('second.zip', files, (410, 360, 1190, 620)))
            keys('Return')
            screen.wait('03-replacement-starts-at-first-entry', ('replacement-000',), ('original-119', 'replacement-119'), capture=True)
            assert xdotool('getactivewindow') == owner, 'Open did not restore the original window'
            assert 'Second.zip' in xdotool('getwindowname', owner)
            assert [hashlib.sha256(path.read_bytes()).digest() for path in (first, second)] == hashes
            report.update(status='captured', source_fixtures_unchanged=True)
            report.pop('last_text', None)
        finally:
            (output / 'replay.json').write_text(json.dumps(report, indent=2) + '\n')
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(3)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait(3)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('application', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--source', required=True)
    run(parser.parse_args())

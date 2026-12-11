"""Check native picker cancellation and backend failure in disposable Linux CI."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import zipfile

from check_wayland_archive_close import Observation, click, keys
from check_x11_archive_open_scroll import await_chooser, xdotool


def run(options):
    if os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted':
        raise SystemExit('Use the disposable Linux capture runner.')
    output = options.output.resolve()
    output.mkdir()
    settings = output / 'portable'
    settings.mkdir()
    commands = output / 'empty-path'
    commands.mkdir()
    (settings / 'settings.json').write_text(json.dumps({
        'appearance': 'light', 'window': {'width': 1440, 'height': 820},
        'pane_sizes': {'favorites': 195, 'inspector': 365},
    }) + '\n')
    fixture = output / 'PickerDemo.zip'
    with zipfile.ZipFile(fixture, 'x') as archive:
        entry = zipfile.ZipInfo('Guide Notes.txt', (2026, 1, 15, 10, 30, 0))
        archive.writestr(entry, b'Archive selection witness.\n')
    original = hashlib.sha256(fixture.read_bytes()).digest()
    report = {'state': 'failed', 'source_commit': options.source, 'mode': options.mode,
              'fixture': fixture.name, 'input': 'XTEST to isolated Openbox', 'frames': []}
    env = {**os.environ, 'ARCFORGE_PORTABLE_HOME': str(settings), 'WINIT_UNIX_BACKEND': 'x11',
           'DBUS_SESSION_BUS_ADDRESS': 'unix:path=' + str(output / 'no-session-bus'),
           'PATH': str(commands), 'RUST_LOG': 'warn,rfd=debug'}
    for key in ('WAYLAND_DISPLAY', 'ARCFORGE_ALERT_GTK'):
        env.pop(key, None)
    helper = options.application.with_name('arcforge-alert-gtk')
    assert helper.is_file() == (options.mode == 'gtk-fallback'), 'Unexpected bundled helper state'
    with (output / 'app.log').open('wb') as log:
        app = subprocess.Popen([options.application, fixture], env=env, stdout=log, stderr=subprocess.STDOUT)
        screen = Observation(app, output, report)
        try:
            first = screen.wait('archive loaded', ('guide notes',))
            owner = xdotool('getactivewindow')
            assert xdotool('getwindowpid', owner) == str(app.pid), 'The workspace never gained focus'
            click(screen.label('guide', first, (130, 110, 1250, 570)))
            selection = ('1 selected', 'archive selection witness')
            screen.wait('01-selected-archive-entry', selection, capture=True)
            keys('ctrl+o')
            error = 'could not open the file chooser'
            if options.mode == 'gtk-fallback':
                dialog = await_chooser(app, owner)
                report['owned_gtk_dialog'] = True
                assert xdotool('getwindowname', dialog).casefold() == 'open archive'
                screen.wait('02-owned-gtk-dialog', (), capture=True)
                assert xdotool('getactivewindow') == dialog, 'The GTK dialog lost focus before Escape'
                keys('Escape')
                screen.wait('03-canceled-gtk-dialog', selection, (error,), capture=True)
            else:
                # The diagnostic names the failed parts and how to fix them:
                # "No D-Bus session bus is running, so the desktop file
                # chooser portal cannot be reached. The bundled GTK file
                # chooser, arcforge-alert-gtk, is missing. To fix this,
                # reinstall ArcForge, or start ArcForge from a desktop session."
                # Short parts, so that a wrapped line does not split one.
                parts = ('session bus', 'cannot be reached', 'arcforge-alert-gtk',
                         'reinstall arcforge', 'desktop session')
                screen.wait('02-picker-unavailable', selection + (error,) + parts, capture=True)
                report['diagnostic_parts'] = parts
            assert xdotool('getactivewindow') == owner, 'The archive window did not retain focus'
            assert hashlib.sha256(fixture.read_bytes()).digest() == original
            report.update(state='passed', selected_preview_retained=True, archive_unchanged=True)
        except Exception as error:
            if screen.image.is_file():
                shutil.copyfile(screen.image, output / '02-unexpected-window.png')
            report['error'] = str(error)
            raise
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
    parser.add_argument('--mode', choices=('gtk-fallback', 'no-backend'), required=True)
    run(parser.parse_args())

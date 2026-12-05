"""Exercise the disk-update commands using real input on an isolated Wayland desktop."""

import csv
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import zipfile

import pyatspi

from check_wayland_archive_close import Observation, active_helper, click, keys
from check_wayland_archive_go import snapshot, wait, walk
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool


ARCHIVE = 'Disk update.zip'
ORIGINAL = {
    'Keep.txt': b'Outside the sync scope.\n',
    'Scope/Match.txt': b'Original content.\n',
    'Scope/Stale.txt': b'Only in the archive.\n',
}
SYNCED = {
    'Keep.txt': ORIGINAL['Keep.txt'],
    'Scope/Match.txt': b'Newer content from disk.\n',
    'Scope/New.txt': b'Only on disk.\n',
}


def fixture(output):
    archive_path = output / ARCHIVE
    with zipfile.ZipFile(archive_path, 'x') as archive:
        for name, payload in ORIGINAL.items():
            info = zipfile.ZipInfo(name, (2022, 1, 15, 10, 30, 0))
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            archive.writestr(info, payload)
    disk = output / 'DiskSource'
    disk.mkdir()
    for name in ('Match.txt', 'New.txt'):
        item = disk / name
        item.write_bytes(SYNCED[f'Scope/{name}'])
        os.utime(item, (1737000000, 1737000000))
    return archive_path, disk


def capture(output, name):
    snapshot(output / f'{name}.png')


def menu_location(output, label, region):
    left, top, width, height = region
    capture(output, 'menu-sample')
    sample = output / 'menu-sample.png'
    cropped = output / 'menu-recognition.png'
    subprocess.run(['convert', str(sample), '-crop', f'{width}x{height}+{left}+{top}',
                    '+repage', '-resize', '200%', str(cropped)], check=True, timeout=6)
    tsv = subprocess.check_output(['tesseract', str(cropped), 'stdout', '--psm', '6', 'tsv'],
                                  text=True, stderr=subprocess.DEVNULL, timeout=6)
    lines = {}
    for token in csv.DictReader(tsv.splitlines(), delimiter='\t'):
        if token['text']:
            identity = tuple(token[key] for key in ('block_num', 'par_num', 'line_num'))
            lines.setdefault(identity, []).append(token)
    expected = label.rstrip('.').casefold().split()
    for line in lines.values():
        words = [token['text'].casefold().rstrip('.>…') for token in line]
        for index in range(len(words) - len(expected) + 1):
            if words[index:index + len(expected)] != expected:
                continue
            first, last = line[index], line[index + len(expected) - 1]
            return (left + (int(first['left']) + int(last['left']) + int(last['width'])) // 4,
                    top + (int(first['top']) * 2 + int(first['height'])) // 4)
    return None


def run(application, output, source):
    portable = output / 'settings'
    portable.mkdir(parents=True)
    (portable / 'settings.json').write_text(json.dumps({
        'appearance': 'light',
        'window': {'width': 1060, 'height': 720},
        'pane_sizes': {'favorites': 180, 'inspector': 300},
    }) + '\n')
    archive, disk = fixture(output)
    original = archive.read_bytes()
    log_path = output / 'wayland-client.log'
    env = {**os.environ, 'ARCFORGE_PORTABLE_HOME': str(portable), 'WAYLAND_DEBUG': 'client'}
    env.pop('DISPLAY', None)
    desktop = pyatspi.Registry.getDesktop(0)
    report = {'source': source, 'platform': platform.platform(), 'desktop': env['XDG_CURRENT_DESKTOP'],
              'status': 'failed', 'steps': {}, 'frames': []}
    steps = report['steps']

    def workspace():
        return next((app for app in desktop if app.name.casefold() == 'arcforge'), None)

    def state(title=ARCHIVE):
        return next((value for name, value in window_state(log_path).items()
                     if title in name and value['keyboard_focus']), None)

    def row(name):
        root = workspace()
        if root is None:
            return None
        return next((node for node in walk(root) if node.getRoleName() == 'table row'
                     and (node.name == name or node.name.startswith(f'{name}, '))), None)

    def dialog(title):
        for app in desktop:
            if app.name.casefold() == 'arcforge':
                continue
            for node in walk(app):
                if (node.getRoleName() in ('file chooser', 'dialog', 'frame')
                        and title.casefold() in node.name.casefold()
                        and node.getState().contains(pyatspi.STATE_SHOWING)):
                    return {'provider': app.name, 'title': node.name, 'role': node.getRoleName()}
        return None

    with log_path.open('wb') as log:
        process = subprocess.Popen([application, archive], env=env, stdout=log, stderr=subprocess.STDOUT)
        screen = Observation(process, output, report)
        try:
            loaded = wait('the archive workspace receives keyboard focus', state)
            scene = screen.wait('00-original-scope', ('scope', 'keep.txt'), capture=True)

            def selected(name):
                item = row(name)
                return item is not None and item.getState().contains(pyatspi.STATE_SELECTED)

            if env['XDG_CURRENT_DESKTOP'] == 'KDE':
                keys('Down')
                wait('initial keyboard selection', lambda: selected('Keep.txt') or selected('Scope'))
                if selected('Keep.txt'):
                    keys('Down')
            else:
                click(screen.label('scope', scene, (325, 210, 800, 500)))
            wait('Scope becomes the selected folder', lambda: selected('Scope'))
            keys('Right')
            wait('Scope expands and shows its original entries', lambda: row('Match.txt') and row('Stale.txt'))

            def opened_menu(label, title, scene_name):
                keys('alt+f')
                point = wait('Update from disk in the File menu', lambda: menu_location(
                    output, 'update from disk', (164, 125, 316, 680)))
                xdotool('mousemove', str(point[0]), str(point[1]))
                submenu = wait(label, lambda: menu_location(
                    output, label, (point[0] + 112, point[1] - 140, 405, 430)))
                shutil.copyfile(output / 'menu-sample.png', output / f'{scene_name}.png')
                report['frames'].append(scene_name)
                click(submenu)
                steps[scene_name] = wait(f'native chooser {title}', lambda: dialog(title))

            def choose(path):
                if path.is_dir() and env['XDG_CURRENT_DESKTOP'] == 'KDE':
                    # Breeze uses a directory dialog whose editable location is
                    # above OK. Its file dialog's Alt+N is a different control.
                    confirm = wait('Breeze folder picker OK', lambda: menu_location(
                        output, 'ok', (1016, 679, 74, 31)))
                    click((confirm[0] - 184, confirm[1] - 38))
                    keys('ctrl+a')
                    xdotool('type', '--clearmodifiers', '--delay', '12', str(path))
                    capture(output, 'folder-path-entered')
                    click(confirm)
                    return
                keys('alt+n' if env['XDG_CURRENT_DESKTOP'] == 'KDE' else 'ctrl+l')
                xdotool('type', '--clearmodifiers', '--delay', '12', str(path))
                keys('Return')

            def review(scene_name, required):
                helper = os.environ.get('ARCFORGE_PROBE_ALERT_HELPER', 'arcforge-alert-gtk')

                def native_detail():
                    helper_pid = active_helper(process, helper)
                    if helper_pid is None:
                        return None
                    for app in desktop:
                        if app.get_process_id() != helper_pid:
                            continue
                        labels = []
                        for node in walk(app):
                            if node.name:
                                labels.append(node.name)
                            try:
                                labels.append(node.queryText().getText(0, -1))
                            except (NotImplementedError, RuntimeError):
                                pass
                        detail = ' '.join(labels)
                        report['last_review_text'] = detail
                        if all(text in detail.casefold() for text in (*required, 'stage changes', 'cancel')):
                            return {'helper': helper, 'labels': labels}
                    return None

                steps[scene_name] = wait(f'{helper} exposes {scene_name}', native_detail)
                capture(output, scene_name)

            def canceled(scene_name):
                keys('Escape')
                restored = wait('Cancel restores focus to the same archive', state)
                assert restored['surface'] == loaded['surface']
                assert row('Match.txt') and row('Stale.txt') and not row('New.txt')
                assert archive.read_bytes() == original
                steps[scene_name] = True

            opened_menu('update files...', 'Choose Files to Update', '01-update-menu')
            capture(output, '02-update-picker')
            choose(disk / 'New.txt')
            review('03-update-adds-new', ('update from disk', '1 added', 'scope', 'new.txt'))
            canceled('update_cancel')

            opened_menu('freshen files...', 'Choose Files to Freshen', '04-freshen-menu')
            choose(disk / 'Match.txt')
            review('05-freshen-replaces-existing', ('freshen existing entries', '1 replaced', 'scope', 'match.txt'))
            canceled('freshen_cancel')

            for attempt in (1, 2):
                opened_menu('synchronize folder...', 'Choose Folder to Synchronize From', f'06-sync-menu-{attempt}')
                if attempt == 1:
                    capture(output, '07-sync-picker')
                choose(disk)
                review(f'08-sync-review-{attempt}', ('synchronize folder', '1 added', '1 replaced',
                       '1 removed', 'scope', 'match.txt', 'new.txt', 'stale.txt'))
                if attempt == 1:
                    canceled('sync_cancel')
                else:
                    click(wait('the rendered Stage Changes button', lambda: menu_location(
                        output, 'stage changes', (410, 155, 640, 685))))

            def synced_rows():
                return row('Match.txt') and row('New.txt') and row('Keep.txt') and not row('Stale.txt')

            wait('synchronized changes in the opened archive', synced_rows)
            assert archive.read_bytes() == original
            wait('the rendered After Save value', lambda: menu_location(
                output, 'after save', (1100, 400, 135, 38)))
            shutil.copyfile(output / 'menu-sample.png', output / '09-staged-sync.png')
            report['frames'].append('09-staged-sync')
            keys('ctrl+z')
            wait('Undo brings back the original scope', lambda: row('Stale.txt') and not row('New.txt'))
            keys('ctrl+shift+z')
            wait('Redo restores the entire staged synchronization', synced_rows)
            keys('ctrl+shift+s')
            steps['save_picker'] = wait('the desktop Save ZIP As dialog', lambda: dialog('save zip as'))
            keys('Return')

            def saved_copy():
                return next((path for path in output.glob('*.zip') if path != archive and state(path.name)), None)

            saved = wait('saved ZIP is open and focused', saved_copy)
            with zipfile.ZipFile(saved) as copy:
                assert copy.testzip() is None
                actual = {name: copy.read(name) for name in copy.namelist() if not name.endswith('/')}
                assert actual == SYNCED, list(actual)
            assert archive.read_bytes() == original
            assert not list(output.glob('.arcforge-save-*'))
            capture(output, '10-saved-copy')
            steps.update(source_unchanged=True, undo_redo_sync=True, verified_output=list(SYNCED))
            report['status'] = 'passed'
        except Exception as error:
            report['error'] = str(error)
            report['visible_windows'] = window_state(log_path)
            report['accessible_windows'] = [
                [app.name, node.getRoleName(), node.name] for app in desktop for node in walk(app)
                if node.getRoleName() in ('file chooser', 'dialog', 'frame') and node.name
            ]
            capture(output, 'failure')
            raise
        finally:
            (output / 'replay.json').write_text(json.dumps(report, indent=2) + '\n')
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)


if __name__ == '__main__':
    hosted = os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted'
    isolated_plasma = (Path('/.dockerenv').exists() and os.environ.get('WAYLAND_DISPLAY') == 'arcforge-plasma')
    assert hosted or isolated_plasma
    assert os.environ.get('WAYLAND_DISPLAY')
    run(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])

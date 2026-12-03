"""Drive Archive Go menu and shortcuts through a nested Wayland desktop."""

import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import time
import zipfile


def run(binary, output):
    output.mkdir()
    settings = output / 'settings'
    settings.mkdir()
    (settings / 'settings.json').write_text(json.dumps({
        'appearance': 'light', 'window': {'width': 1100, 'height': 700},
        'pane_sizes': {'favorites': 180, 'inspector': 300},
    }))
    fixture = output / 'Folders.zip'
    with zipfile.ZipFile(fixture, 'x') as archive:
        for name in ('Root.txt', 'Shelf/Child.txt', 'Shelf/Branch/Leaf.txt'):
            record = zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0))
            record.create_system = 3
            archive.writestr(record, b'ArcForge synthetic navigation marker.\n')
    digest = hashlib.sha256(fixture.read_bytes()).digest()
    log = (output / 'arcforge.log').open('wb')
    env = {**os.environ, 'ARCFORGE_PORTABLE_HOME': str(settings), 'WAYLAND_DEBUG': 'client'}
    assert env['XDG_SESSION_TYPE'] == 'wayland' and env.get('WAYLAND_DISPLAY')
    env.pop('DISPLAY')
    app = subprocess.Popen([binary, fixture], stdout=log, stderr=subprocess.STDOUT, env=env)
    screenshots = []
    last_frame = output / 'last-frame.png'
    ocr_image = output / 'ocr.png'
    crop_x, crop_y, scale = 165, 55, 2
    report = {'status': 'failed', 'source_commit': os.environ['PRODUCT_SHA'],
              'platform': platform.platform(), 'os_release': platform.freedesktop_os_release()['PRETTY_NAME'],
              'desktop': os.environ['XDG_CURRENT_DESKTOP'], 'package_versions': os.environ['ARCFORGE_COMPOSITOR_VERSION'],
              'display': 'Nested Wayland on an X11 1600 × 1000 root display at 96 DPI',
              'input': 'Outer XTEST delivered as native Wayland input', 'frames': screenshots}

    def wait_frame(need=(), exclude=(), capture=None):
        deadline = time.monotonic() + 18
        text = ''
        while time.monotonic() < deadline:
            if app.poll() is not None:
                raise RuntimeError(f'ArcForge exited {app.returncode}')
            subprocess.run(['import', '-window', 'root', last_frame], check=True, timeout=5)
            subprocess.run(['convert', last_frame, '-crop', f'1108x731+{crop_x}+{crop_y}', '+repage', '-resize', '200%', '-colorspace', 'Gray', '-threshold', '78%', ocr_image], check=True, timeout=5)
            result = subprocess.run(['tesseract', ocr_image, 'stdout', '--psm', '11', 'tsv'],
                                    check=True, capture_output=True, text=True, timeout=6)
            words = list(csv.DictReader(result.stdout.splitlines(), delimiter='\t'))
            text = ' '.join(word['text'].lower() for word in words if word['text'])
            if (all(re.search(expected, text) for expected in need)
                    and not any(re.search(absent, text) for absent in exclude)):
                if capture:
                    (output / f'{capture}.png').write_bytes(last_frame.read_bytes())
                    screenshots.append(capture)
                return words
            time.sleep(0.10)
        report['last_ocr'] = text
        raise RuntimeError(f'Expected {need}, no {exclude}, at {capture}')

    def key(*chords):
        subprocess.run(['xdotool', 'key', '--clearmodifiers', *chords], check=True, timeout=5)

    def click(label, min_x=0):
        tokens = wait_frame((rf'\b{label}\b',))
        hits = [token for token in tokens if token['text'].casefold() == label and crop_x + int(token['left']) // scale >= min_x]
        if not hits:
            raise AssertionError(f'No clickable {label} label after x={min_x}')
        row = hits[-1]
        x = crop_x + (int(row['left']) + int(row['width']) // 2) // scale
        y = crop_y + (int(row['top']) + int(row['height']) // 2) // scale
        subprocess.run(['xdotool', 'mousemove', '--sync', str(x), str(y), 'click', '1'], check=True, timeout=5)

    try:
        wait_frame((r'\broot', r'shelf'))
        subprocess.run(['xdotool', 'mousemove', '--sync', '580', '350', 'click', '1'], check=True, timeout=5)
        key('alt+g')
        wait_frame((r'open folder', r'enclosing folder'), capture='01-go-at-root')
        key('Escape')
        click('shelf', min_x=180)
        key('Return')
        wait_frame((r'\bbranch', r'\b2 visible rows\b'), (r'\broot',), capture='02-enter-selected-folder')
        click('branch', min_x=180)
        key('Return')
        wait_frame((r'shelf\s*/\s*branch',), (r'\bchild', r'\broot'), capture='03-enter-nested-folder')
        key('alt+g')
        wait_frame((r'enclosing folder',), capture='04-go-in-nested-folder')
        click('enclosing')
        wait_frame((r'\bbranch', r'\b2 visible rows\b'), (r'shelf\s*/\s*branch',), capture='05-enclosing-menu-item')
        key('alt+Up')
        wait_frame((r'\broot', r'shelf'), (r'\bchild',), capture='06-enclosing-shortcut')
        key('alt+Left')
        wait_frame((r'\bbranch', r'\b2 visible rows\b'), (r'\broot',), capture='07-back-to-previous-folder')
        assert hashlib.sha256(fixture.read_bytes()).digest() == digest
        trace = (output / 'arcforge.log').read_bytes()
        assert re.search(rb'wl_keyboard[@#]\d+\.key\(', trace), 'No native Wayland key input'
        assert re.search(rb'wl_pointer[@#]\d+\.button\(', trace), 'No native Wayland pointer click'
        report['native_wayland_keyboard'] = True
        report['native_wayland_pointer'] = True
        report['source_unchanged'] = True
        report['status'] = 'captured'
    finally:
        (output / 'replay.json').write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n')
        if app.poll() is None:
            try:
                app.terminate()
                app.wait(3)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(3)
            except PermissionError:
                pass  # The disposable container is removed by the caller.
        log.close()


if __name__ == '__main__':
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('application', type=Path)
    cli.add_argument('output', type=Path)
    options = cli.parse_args()
    run(options.application, options.output)

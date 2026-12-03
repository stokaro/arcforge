"""Drive Archive Go menu and shortcuts in an isolated Openbox desktop."""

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
        'appearance': 'light', 'window': {'width': 1180, 'height': 756},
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
    app = subprocess.Popen([binary, fixture], stdout=log, stderr=subprocess.STDOUT,
                           env={**os.environ, 'ARCFORGE_PORTABLE_HOME': str(settings)})
    screenshots = []
    last_frame = output / 'last-frame.png'
    ocr_image = output / 'ocr.png'
    report = {'status': 'failed', 'source_commit': os.environ['PRODUCT_SHA'],
              'platform': platform.platform(), 'os_release': platform.freedesktop_os_release()['PRETTY_NAME'],
              'desktop': subprocess.check_output(['openbox', '--version'], text=True).splitlines()[0],
              'display': 'X11 1600 × 1000 at 96 DPI', 'input': 'XTEST into Openbox', 'frames': screenshots}

    def wait_frame(need=(), exclude=(), capture=None):
        deadline = time.monotonic() + 18
        text = ''
        while time.monotonic() < deadline:
            if app.poll() is not None:
                raise RuntimeError(f'ArcForge exited {app.returncode}')
            subprocess.run(['import', '-window', 'root', last_frame], check=True, timeout=5)
            subprocess.run(['convert', last_frame, '-resize', '200%', '-colorspace', 'Gray', '-threshold', '78%', ocr_image], check=True, timeout=5)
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
        hits = [token for token in tokens if token['text'].casefold() == label and int(token['left']) // 2 >= min_x]
        if not hits:
            raise AssertionError(f'No clickable {label} label after x={min_x}')
        row = hits[-1]
        x = (int(row['left']) + int(row['width']) // 2) // 2
        y = (int(row['top']) + int(row['height']) // 2) // 2
        subprocess.run(['xdotool', 'mousemove', '--sync', str(x), str(y), 'click', '1'], check=True, timeout=5)

    try:
        wait_frame((r'\broot', r'shelf'))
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
        report['source_unchanged'] = True
        report['status'] = 'captured'
    finally:
        (output / 'replay.json').write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n')
        if app.poll() is None:
            app.terminate()
            try:
                app.wait(3)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(3)
        log.close()


if __name__ == '__main__':
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('application', type=Path)
    cli.add_argument('output', type=Path)
    options = cli.parse_args()
    run(options.application, options.output)

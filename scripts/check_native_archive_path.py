"""Exercise the archive path with pointer input and composed desktop captures."""

import argparse
import csv
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import time
import zipfile

from PIL import Image, ImageGrab, ImageOps


class Windows:
    def __init__(self):
        self.user = ctypes.WinDLL('user32', use_last_error=True)
        self.user.GetForegroundWindow.restype = wintypes.HWND
        self.user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
        self.user.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
        self.user.SystemParametersInfoW.argtypes = [wintypes.UINT, wintypes.UINT, ctypes.POINTER(wintypes.RECT), wintypes.UINT]
        self.user.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wintypes.UINT]
        self.positioned = False
        self.user.GetDpiForWindow.argtypes = [wintypes.HWND]
        self.user.SetThreadDpiAwarenessContext.argtypes = [ctypes.c_void_p]
        self.user.SetThreadDpiAwarenessContext.restype = ctypes.c_void_p
        assert self.user.SetThreadDpiAwarenessContext(ctypes.c_void_p(-4))
        self.dwm = ctypes.WinDLL('dwmapi')
        self.dwm.DwmGetWindowAttribute.argtypes = [wintypes.HWND, wintypes.DWORD, ctypes.POINTER(wintypes.RECT), wintypes.DWORD]

    def foreground(self, pid):
        window = self.user.GetForegroundWindow()
        process = wintypes.DWORD()
        if window:
            self.user.GetWindowThreadProcessId(window, ctypes.byref(process))
        if process.value != pid:
            return None
        assert self.user.GetDpiForWindow(window) == 96, 'Windows probe requires 96 DPI'
        frame = wintypes.RECT()
        assert self.dwm.DwmGetWindowAttribute(window, 9, ctypes.byref(frame), ctypes.sizeof(frame)) == 0
        work = wintypes.RECT()
        assert self.user.SystemParametersInfoW(0x0030, 0, ctypes.byref(work), 0)
        width, height = frame.right - frame.left, frame.bottom - frame.top
        assert width <= work.right - work.left and height <= work.bottom - work.top, 'ArcForge exceeds the Windows work area'
        if not self.positioned:
            outer = wintypes.RECT()
            assert self.user.GetWindowRect(window, ctypes.byref(outer))
            x = (work.left + work.right - width) // 2 + outer.left - frame.left
            y = (work.top + work.bottom - height) // 2 + outer.top - frame.top
            assert self.user.SetWindowPos(window, None, x, y, 0, 0, 0x0015)
            self.positioned = True
            return None
        assert work.left <= frame.left < frame.right <= work.right and work.top <= frame.top < frame.bottom <= work.bottom
        return frame.left, frame.top, frame.right, frame.bottom

    def click(self, point, count):
        # Re-enter the target after a native menu closes even when consecutive
        # actions use the same screen point.
        assert self.user.SetCursorPos(point[0] + 8, point[1] + 6)
        time.sleep(0.04)
        assert self.user.SetCursorPos(*point)
        time.sleep(0.10)
        for _ in range(count):
            self.user.mouse_event(0x0002, 0, 0, 0, 0)
            time.sleep(0.035)
            self.user.mouse_event(0x0004, 0, 0, 0, 0)
            time.sleep(0.065)


class Linux:
    def foreground(self, pid):
        active = subprocess.run(['xdotool', 'getactivewindow'], text=True, capture_output=True)
        if active.returncode:
            return None
        window = active.stdout.strip()
        found = subprocess.run(['xdotool', 'getwindowpid', window], text=True, capture_output=True)
        if found.returncode or found.stdout.strip() != str(pid):
            return None
        info = subprocess.check_output(['xwininfo', '-id', window], text=True)
        x, y, width, height = (int(re.search(key + r':\s*(-?\d+)', info)[1])
                               for key in ('Absolute upper-left X', 'Absolute upper-left Y', 'Width', 'Height'))
        return x, y, x + width, y + height

    def click(self, point, count):
        x, y = map(str, point)
        subprocess.run(['xdotool', 'mousemove', '--sync', x, y,
                        'click', '--repeat', str(count), '--delay', '100', '1'], check=True, timeout=5)


def run(options):
    root = options.output
    root.mkdir()
    settings = root / 'settings'
    settings.mkdir()
    (settings / 'settings.json').write_text(json.dumps({
        'appearance': 'light', 'window': {'width': 944, 'height': 620},
        'pane_sizes': {'favorites': 180, 'inspector': 300},
    }))
    fixture = root / 'ArchiveCrumb.zip'
    with zipfile.ZipFile(fixture, 'x') as archive:
        for name in ('RootMarker.txt', 'CrumbParent/ParentMarker.txt',
                     'CrumbParent/CrumbBranch/LeafMarker.txt'):
            entry = zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0))
            archive.writestr(entry, b'ArcForge synthetic navigation marker.\n')
    checksum = hashlib.sha256(fixture.read_bytes()).hexdigest()
    windows = os.name == 'nt'
    desktop = Windows() if windows else Linux()
    env = {**os.environ, 'ARCFORGE_PORTABLE_HOME': str(settings)}
    captures = []
    report = {'status': 'failed', 'captures': captures, 'platform': platform.platform(),
              'source_commit': os.environ['PRODUCT_SHA'], 'harness_commit': os.environ['GITHUB_SHA'],
              'input': 'Win32 pointer events' if windows else 'XTEST into Openbox',
              'capture': 'DWM window with title bar' if windows else 'X11 client area',
              'fixture_sha256': checksum, 'theme': 'light', 'dpi': 96}
    log = (root / 'arcforge.log').open('wb')
    app = subprocess.Popen([options.application.resolve(), fixture.resolve()], env=env,
                           stdout=log, stderr=subprocess.STDOUT)
    last_frame = root / 'last-frame.png'
    ocr_image = root / 'ocr.png'

    def observe(need, absent=(), stage=None):
        deadline = time.monotonic() + 24
        observed = {}
        while time.monotonic() < deadline:
            if app.poll() is not None:
                raise RuntimeError(f'ArcForge exited {app.returncode}')
            bounds = desktop.foreground(app.pid)
            if not bounds:
                time.sleep(0.15)
                continue
            frame = ImageGrab.grab(bbox=bounds)
            frame.save(last_frame)
            ocr = frame.resize((2 * frame.width, 2 * frame.height), Image.Resampling.LANCZOS)
            ImageOps.grayscale(ocr).save(ocr_image)
            tsv = subprocess.check_output([options.ocr, str(ocr_image), 'stdout', '--psm', '11', 'tsv'],
                                          stderr=subprocess.DEVNULL, encoding='utf-8', timeout=6)
            rows = csv.DictReader(tsv.splitlines(), delimiter='\t')
            observed = {}
            for row in rows:
                word = re.sub(r'[^a-z0-9]', '', row['text'].split('.', 1)[0].casefold())
                if word == 'archivecrumbzip':
                    word = 'archivecrumb'
                if not word:
                    continue
                x = (int(row['left']) + int(row['width']) // 2) // 2
                y = (int(row['top']) + int(row['height']) // 2) // 2
                if 175 < x < 640:
                    zone = 'path' if y > frame.height - 70 else 'table' if 93 < y < frame.height - 75 else 'other'
                    if zone != 'other':
                        observed[(zone, word)] = (bounds[0] + x, bounds[1] + y)
            if all(word in observed for word in need) and not any(word in observed for word in absent):
                if stage:
                    frame.save(root / f'{stage}.png')
                    captures.append({'stage': stage, 'pixels': list(frame.size), 'present': need, 'absent': absent})
                return observed
            time.sleep(0.15)
        report['last_observed'] = sorted(observed)
        raise AssertionError(f'Expected {need}, absent {absent}, at {stage}')

    def click(zone, word, count=1):
        point = observe(((zone, word),))[(zone, word)]
        desktop.click(point, count)

    table = 'table'
    path = 'path'
    parent = 'crumbparent'
    branch = 'crumbbranch'
    leaf = 'leafmarker'
    marker = 'parentmarker'
    archive = 'archivecrumb'
    try:
        observe(((table, 'rootmarker'), (table, parent), (path, archive)))
        click(table, parent, 2)
        observe(((table, marker), (table, branch), (path, parent)), ((table, 'rootmarker'),))
        click(table, branch, 2)
        observe(((table, leaf), (path, parent), (path, branch)), ((table, marker),))
        click(table, leaf)
        observe(((table, leaf), (path, parent), (path, branch), (path, leaf)),
                ((table, marker),), '01-selected-nested-file')
        click(path, parent)
        observe(((table, marker), (table, branch), (path, parent)),
                ((table, leaf), (path, leaf), (path, branch)), '02-after-one-parent-click')
        click(path, archive)
        observe(((table, 'rootmarker'), (table, parent), (path, archive)),
                ((table, marker), (path, parent)), '03-after-one-root-click')
        assert hashlib.sha256(fixture.read_bytes()).hexdigest() == checksum
        report['source_unchanged'] = True
        report['status'] = 'captured'
    finally:
        (root / 'replay.json').write_text(json.dumps(report, indent=2) + '\n')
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
    cli.add_argument('--ocr', default='tesseract')
    assert os.environ.get('GITHUB_ACTIONS') == 'true' and os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted'
    run(cli.parse_args())

"""Exercise Windows caption Go commands with real keyboard and mouse input."""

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

from PIL import Image, ImageGrab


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

    def key(self, *keys):
        key_codes = {'Alt': 0x12, 'Left': 0x25, 'Right': 0x27, 'Control': 0x11, 'Escape': 0x1b, 'Home': 0x24, 'Up': 0x26, 'Enter': 0x0d}
        codes = [(key_codes[k] if k in key_codes else ord(k.upper()), int(k in ('Left', 'Right', 'Home', 'Up'))) for k in keys]
        for code, extended in codes:
            self.user.keybd_event(code, 0, extended, 0)
        for code, extended in reversed(codes):
            self.user.keybd_event(code, 0, extended | 2, 0)
        self.dwm.DwmFlush()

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


def run(options):
    options.output.mkdir()
    root = options.output
    settings = root / 'settings'
    settings.mkdir()
    (settings / 'settings.json').write_text(json.dumps({
        'appearance': 'light', 'window': {'width': 944, 'height': 620},
        'pane_sizes': {'favorites': 180, 'inspector': 300},
    }))
    fixture = root / 'Folders.zip'
    with zipfile.ZipFile(fixture, 'w') as archive:
        for name in ['Root.txt', 'Shelf/Child.txt', 'Shelf/Branch/Leaf.txt']:
            record = zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0))
            record.create_system = 3
            archive.writestr(record, b'Sample\n')
    checksum = hashlib.sha256(fixture.read_bytes()).hexdigest()
    desktop = Windows()
    env = {**os.environ, 'ARCFORGE_PORTABLE_HOME': str(settings)}
    app = subprocess.Popen([options.application, fixture], env=env)
    stages = []
    report = {'status': 'failed', 'stages': stages, 'fixture_sha256': checksum,
              'platform': platform.platform(), 'harness_commit': os.environ['GITHUB_SHA'],
              'input': 'Win32 keyboard event injection', 'source_commit': os.environ['PRODUCT_SHA'],
              'observation': 'Composed native caption menu and archive folder changes'}

    def wait_frame(need=(), exclude=(), capture=None):
        deadline = time.monotonic() + 16
        words = {}
        while time.monotonic() < deadline:
            if app.poll() is not None:
                raise RuntimeError(f'ArcForge exited {app.returncode}')
            bounds = desktop.foreground(app.pid)
            if bounds and bounds[2] - bounds[0] > 800:
                frame = ImageGrab.grab(bbox=bounds)
                candidate = root / 'last-frame.png'
                frame.save(candidate)
                input_image = root / 'ocr-input.png'
                frame.resize((2 * frame.width, 2 * frame.height), Image.Resampling.LANCZOS).save(input_image)
                tsv = subprocess.check_output([options.ocr, str(input_image), 'stdout', '--psm', '11', 'tsv'], stderr=subprocess.DEVNULL, encoding='utf-8', timeout=5)
                rows = list(csv.DictReader(tsv.splitlines(), delimiter='\t'))
                tokens = [(row['text'].casefold().strip(),
                    (int(row['left']) + int(row['width']) // 2) // 2,
                    (int(row['top']) + int(row['height']) // 2) // 2,
                ) for row in rows if row['text'] and row['text'].strip()]
                words = {word: (bounds[0] + x, bounds[1] + y) for word, x, y in tokens}
                if all(word in words for word in need) and not any(word in words for word in exclude):
                    if capture:
                        frame.save(root / f'{capture}.png')
                        stages.append({'stage': capture, 'present': list(need),
                                       'absent': list(exclude), 'frame_pixels': list(frame.size)})
                    return words
            time.sleep(0.12)
        report['last_ocr'] = sorted(words)
        raise RuntimeError(f'Expected {need}, no {exclude}, at {capture}')

    def press(*keys):
        assert desktop.foreground(app.pid), 'The native ArcForge window is not active'
        desktop.key(*keys)

    def click(label, count=1):
        words = wait_frame((label,))
        desktop.click(words[label], count)

    try:
        wait_frame(('root.txt', 'shelf'))
        press('Alt', 'g')
        wait_frame(('open', 'enclosing', 'folder'), capture='01-go-at-root')
        press('Escape')
        click('shelf')
        press('Enter')
        wait_frame(('child.txt', 'branch'), ('root.txt',), capture='02-enter-selected-folder')
        click('branch')
        press('Enter')
        wait_frame(('shelf/branch', 'visible', 'row'), ('child.txt', 'root.txt'), capture='03-enter-nested-folder')
        press('Alt', 'g')
        wait_frame(('enclosing', 'folder'), capture='04-go-in-nested-folder')
        click('enclosing')
        wait_frame(('child.txt', 'branch'), ('shelf/branch', 'root.txt'), capture='05-enclosing-menu-item')
        press('Alt', 'Up')
        wait_frame(('root.txt', 'shelf'), ('child.txt',), capture='06-enclosing-shortcut')
        press('Alt', 'Left')
        wait_frame(('child.txt', 'branch'), ('root.txt',), capture='07-back-to-previous-folder')
        assert hashlib.sha256(fixture.read_bytes()).hexdigest() == checksum
        report['tesseract'] = subprocess.check_output([options.ocr, '--version'], text=True).splitlines()[0]
        report['status'] = 'captured'
    finally:
        (root / 'history.json').write_text(json.dumps(report, indent=2) + '\n')
        if app.poll() is None:
            app.terminate()
            try:
                app.wait(3)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(3)


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('application', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--ocr', default='tesseract')
    assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true' and os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted'
    run(parser.parse_args())

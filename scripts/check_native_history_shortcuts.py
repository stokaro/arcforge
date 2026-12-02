"""Exercise the shipping Go menu and native keyboard input on Windows/X11."""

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
        key_codes = {'Alt': 0x12, 'Left': 0x25, 'Right': 0x27, 'Control': 0x11, 'Escape': 0x1b}
        codes = [(key_codes[k] if k in key_codes else ord(k.upper()), int(k in ('Left', 'Right'))) for k in keys]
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


class X11:
    def __init__(self):
        self.wm = subprocess.Popen(['openbox'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.window = None

    def foreground(self, pid):
        def xdotool(*items):
            return subprocess.check_output(['xdotool', *items], timeout=3, text=True, stderr=subprocess.DEVNULL).strip()

        try:
            if self.window is None:
                self.window = xdotool('search', '--onlyvisible', '--pid', str(pid)).splitlines()[-1]
                xdotool('windowmove', self.window, '235', '115')
                xdotool('windowactivate', '--sync', self.window)
            if xdotool('getactivewindow') != self.window:
                return None
            properties = subprocess.check_output(['xwininfo', '-id', self.window], text=True)
            def value(key):
                return int(re.search(rf'^\s*{key}:\s*(-?\d+)\s*$', properties, re.MULTILINE)[1])
            # Openbox's outer frame is the X11 parent of the managed client.
            tree = subprocess.check_output(['xwininfo', '-id', self.window, '-tree'], text=True)
            parent = re.search(r'Parent window id:\s*(0x[\da-f]+)', tree)[1]
            properties = subprocess.check_output(['xwininfo', '-id', parent], text=True)
            left, top = value('Absolute upper-left X'), value('Absolute upper-left Y')
            return left, top, left + value('Width'), top + value('Height')
        except (IndexError, subprocess.CalledProcessError, subprocess.TimeoutExpired):
            return None

    def key(self, *keys):
        subprocess.run(['xdotool', 'key', '+'.join(keys)], check=True)

    def click(self, point, count):
        subprocess.run(['xdotool', 'mousemove', *map(str, point)], check=True, timeout=5)
        time.sleep(0.07)
        subprocess.run(['xdotool', 'click', '--repeat', str(count), '--delay', '100', '1'], check=True, timeout=5)


def run(options):
    options.output.mkdir()
    root = options.output
    home = root / 'home'
    (home / 'Example folders').mkdir(parents=True)
    settings = root / 'settings'
    settings.mkdir()
    (settings / 'settings.json').write_text(json.dumps({
        'appearance': 'light', 'window': {'width': 944, 'height': 620},
        'pane_sizes': {'favorites': 180, 'inspector': 300},
    }))
    fixture = root / 'Navigation.zip'
    with zipfile.ZipFile(fixture, 'w') as archive:
        for name in ['RootMarker.txt', 'Alpha/AlphaMarker.txt', 'Alpha/Beta/BetaMarker.txt']:
            record = zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0))
            record.create_system = 3
            archive.writestr(record, b'Sample\n')
    checksum = hashlib.sha256(fixture.read_bytes()).hexdigest()
    desktop = Windows() if os.name == 'nt' else X11()
    env = {**os.environ, 'HOME': str(home), 'ARCFORGE_PORTABLE_HOME': str(settings)}
    app = subprocess.Popen([options.application, fixture], env=env)
    stages = []
    report = {'status': 'failed', 'stages': stages, 'fixture_sha256': checksum,
              'platform': platform.platform(), 'harness_commit': os.environ['GITHUB_SHA'],
              'input': 'Win32 keyboard/mouse event injection' if os.name == 'nt' else 'X11 XTEST through xdotool',
              'observation': 'Archive row markers and Windows breadcrumb in composed desktop pixels read by Tesseract'}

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
                recognized = set(words)
                observed_breadcrumb = None
                if isinstance(desktop, Windows):
                    # Small native file names can split into separate OCR words. The
                    # archive bar supplies an independent current-location check.
                    for token, label_x, label_y in tokens:
                        if token.replace('.', '') != 'navigationzip' or not (220 < label_x < 430 and 77 < label_y < 162):
                            continue
                        location = ' '.join(word for word, x, y in tokens if label_x < x < 640 and abs(label_y - y) <= 6)
                        folder = 'Beta' if re.search(r'\bbeta\b', location) else 'Alpha' if re.search(r'\balpha\b', location) else None
                        if folder:
                            observed_breadcrumb = folder
                            recognized.add(folder.lower() + 'marker.txt')
                        break
                if all(word in recognized for word in need) and not any(word in recognized for word in exclude):
                    if capture:
                        frame.save(root / f'{capture}.png')
                        stages.append({'stage': capture, 'present': list(need), 'absent': list(exclude), 'frame_pixels': list(frame.size), 'breadcrumb': observed_breadcrumb})
                    return words
            time.sleep(0.12)
        report['last_ocr'] = sorted(words)
        raise RuntimeError(f'Expected {need} while excluding {exclude} at {capture}')

    def press(*keys):
        assert desktop.foreground(app.pid), 'The native ArcForge window is not active'
        desktop.key(*keys)

    def click(label, count=1):
        words = wait_frame((label,))
        desktop.click(words[label], count)

    try:
        root_marker, alpha_marker, beta_marker = 'rootmarker.txt', 'alphamarker.txt', 'betamarker.txt'
        wait_frame((root_marker,), (alpha_marker, beta_marker))
        click('alpha', 2)
        wait_frame((alpha_marker,), (root_marker, beta_marker))
        click('beta', 2)
        wait_frame((beta_marker,), (root_marker, alpha_marker))
        click('go')
        wait_frame(('back',), capture='01-go-at-history-tip')
        click('back')
        wait_frame((alpha_marker,), (root_marker, beta_marker), '04-menu-back')
        press('Alt', 'Right')
        wait_frame((beta_marker,), (root_marker, alpha_marker))
        press('Alt', 'Left')
        wait_frame((alpha_marker,), (root_marker, beta_marker), '02-keyboard-back')
        press('Alt', 'Right')
        wait_frame((beta_marker,), (root_marker, alpha_marker), '03-keyboard-forward')
        press('Control', 'f')
        for letter in 'marker':
            press(letter)
        wait_frame((beta_marker, 'marker'), (root_marker, alpha_marker))
        press('Alt', 'Left')
        time.sleep(0.4)
        wait_frame((beta_marker, 'marker'), (root_marker, alpha_marker), '05-focused-search')
        if isinstance(desktop, Windows):
            press('Alt', 'g')
            wait_frame(('back',), capture='06-windows-mnemonic')
            press('Escape')
        assert hashlib.sha256(fixture.read_bytes()).hexdigest() == checksum
        report['tesseract'] = subprocess.check_output([options.ocr, '--version'], text=True).splitlines()[0]
        report['status'] = 'captured'
    finally:
        (root / 'history.json').write_text(json.dumps(report, indent=2) + '\n')
        for process in [app, getattr(desktop, 'wm', None)]:
            if process is not None and process.poll() is None:
                process.terminate()
                try:
                    process.wait(3)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(3)


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('application', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--ocr', default='tesseract')
    assert os.environ.get('GITHUB_ACTIONS') == 'true' and os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted'
    run(parser.parse_args())

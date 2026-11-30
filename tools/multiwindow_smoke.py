"""Windows mouse drag smoke with isolated cmd shells; never uses real agents.

Checks detach, cross-window insertion, Escape, persistence and launch forwarding.
Stops if another application takes keyboard focus during a drag.
"""
import argparse
import ctypes as c
from pathlib import Path
import subprocess
import time
import tomllib
import windows_smoke as ui


def windows(pid):
    found = []
    @ui.CALLBACK
    def collect(hwnd, _):
        owner = ui.w.DWORD()
        ui.u.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if owner.value == pid and ui.u.IsWindowVisible(hwnd):
            title = c.create_unicode_buffer(256)
            ui.u.GetWindowTextW(hwnd, title, 256)
            if title.value.startswith('AstraTerm'):
                found.append(hwnd)
        return True
    ui.u.EnumWindows(collect, 0)
    return found


def focus(hwnd):
    foreground = ui.u.GetForegroundWindow()
    other = ui.u.GetWindowThreadProcessId(foreground, None) if foreground else 0
    current = c.WinDLL('kernel32').GetCurrentThreadId()
    attached = other and ui.u.AttachThreadInput(current, other, True)
    try:
        ui.u.BringWindowToTop(hwnd)
        ui.u.SetForegroundWindow(hwnd)
    finally:
        if attached:
            ui.u.AttachThreadInput(current, other, False)
    ui.wait_until(lambda: ui.u.GetForegroundWindow() == hwnd)


def client(hwnd, x, y):
    point = ui.w.POINT(x, y)
    assert ui.u.ClientToScreen(hwnd, c.byref(point))
    return point.x, point.y


def mouse(flags):
    event = ui.INPUT(0, ui.UNION(mouse=ui.MOUSE(0, 0, 0, flags, 0, 0)))
    assert ui.u.SendInput(1, c.byref(event), c.sizeof(event)) == 1


def drag(pid, hwnd, start, end, cancel=False):
    focus(hwnd)
    ui.u.SetCursorPos(*start)
    mouse(2)
    try:
        for step in range(1, 26):
            active = ui.w.DWORD()
            ui.u.GetWindowThreadProcessId(ui.u.GetForegroundWindow(), c.byref(active))
            assert active.value == pid, 'Another app took focus; stopping mouse smoke'
            x = round(start[0] + (end[0]-start[0])*step/25)
            y = round(start[1] + (end[1]-start[1])*step/25)
            ui.u.SetCursorPos(x, y)
            time.sleep(.025)
        time.sleep(.2)
        if cancel:
            ui.chord(ui.u.GetForegroundWindow(), 0x1B)
    finally:
        mouse(4)
    time.sleep(.4)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', default='target/release/astra-term.exe')
    opt = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    exe = (repo/opt.exe).resolve()
    artifacts = repo/'target'/'multiwindow-smoke'/str(time.time_ns())
    profile = artifacts/'profile'
    profile.mkdir(parents=True)
    (profile/'config.toml').write_text('shell=["cmd.exe","/D","/Q"]\n', encoding='utf-8')
    session = profile/'session.toml'
    def saved(counts):
        try:
            value = tomllib.loads(session.read_text(encoding='utf-8'))
            return value if sorted(len(w['tabs']) for w in value.get('windows', [])) == sorted(counts) else False
        except (OSError, ValueError):
            return False
    previous = ui.u.GetForegroundWindow()
    p = None
    try:
        p, first = ui.launch(exe, profile, ['--cwd',str(profile),'--','cmd.exe','/D','/Q'])
        ui.u.SetWindowPos(first, 0, 30, 80, 650, 430, 0x14)
        ui.chord(first, 0x11, 0x43)
        ui.text(first, 'set "ASTRA_MOVE_TOKEN=still-alive"'); ui.chord(first, 0x0D)
        ui.text(first, 'echo %ASTRA_MOVE_TOKEN%> before.txt'); ui.chord(first, 0x0D)
        ui.wait_until(lambda: (profile/'before.txt').exists())
        assert (profile/'before.txt').read_text().strip() == 'still-alive', 'Concurrent keyboard input before drag'
        ui.text(first, 'title LIVE'); ui.chord(first, 0x0D)
        ui.chord(first, 0x11, 0x10, 0x54)
        ui.capture(first, artifacts/'before.png')
        ui.wait_until(lambda: saved([2]))
        screen = (ui.u.GetSystemMetrics(0), ui.u.GetSystemMetrics(1))
        outside = (min(screen[0]-120, 950), min(screen[1]-100, 700))
        drag(p.pid, first, client(first,140,16), outside)
        ui.wait_until(lambda: len(windows(p.pid)) == 2)
        ui.wait_until(lambda: saved([1,1]))
        detached = next(hwnd for hwnd in windows(p.pid) if hwnd != first)
        ui.capture(detached, artifacts/'detached.png')
        focus(detached)
        ui.text(detached, 'echo %ASTRA_MOVE_TOKEN%> detached.txt'); ui.chord(detached, 0x0D)
        ui.wait_until(lambda: (profile/'detached.txt').exists())
        assert (profile/'detached.txt').read_text().strip() == 'still-alive'
        # Position two windows side by side and cancel the first merge attempt.
        width = min(650, (screen[0]-90)//2)
        ui.u.SetWindowPos(first, 0, 20, 70, width, 430, 0x14)
        ui.u.SetWindowPos(detached, 0, width+50, 70, width, 430, 0x14)
        time.sleep(.3)
        drag(p.pid, detached, client(detached,140,16), client(first,120,16), cancel=True)
        assert len(windows(p.pid)) == 2
        assert saved([1,1])
        drag(p.pid, detached, client(detached,140,16), client(first,120,16))
        ui.wait_until(lambda: len(windows(p.pid)) == 1)
        ui.wait_until(lambda: saved([2]))
        focus(first)
        ui.text(first, 'echo %ASTRA_MOVE_TOKEN%> merged.txt'); ui.chord(first, 0x0D)
        ui.wait_until(lambda: (profile/'merged.txt').exists())
        assert (profile/'merged.txt').read_text().strip() == 'still-alive'
        ui.capture(first, artifacts/'merged.png')
        # A fresh OS launch must forward its cwd/command to this same process.
        ui.u.ShowWindow(first, 6)  # A minimized principal window must still accept launches.
        secondary = subprocess.run([str(exe),'--config-dir',str(profile),'--cwd',str(profile),'--','cmd.exe','/D','/Q'], capture_output=True, timeout=15)
        assert secondary.returncode == 0, secondary.stderr.decode(errors='replace')
        ui.wait_until(lambda: len(windows(p.pid)) == 2)
        ui.wait_until(lambda: saved([2,1]))
        ui.u.ShowWindow(first, 9)
        state = session.read_bytes()
        # Closing the principal native window must preserve the other live shell.
        second = next(hwnd for hwnd in windows(p.pid) if hwnd != first)
        focus(second)
        ui.text(second, 'set OTHER_KEEP=promoted-alive'); ui.chord(second, 0x0D)
        focus(first)
        ui.u.PostMessageW(first, 0x0010, 0, 0)
        time.sleep(.3)
        ui.chord(first, 0x11, 0x0D)
        ui.wait_until(lambda: len(windows(p.pid)) == 1)
        ui.wait_until(lambda: saved([1]))
        promoted = windows(p.pid)[0]
        focus(promoted)
        ui.text(promoted, 'echo %OTHER_KEEP%> promoted.txt'); ui.chord(promoted, 0x0D)
        ui.wait_until(lambda: (profile/'promoted.txt').exists())
        assert (profile/'promoted.txt').read_text().strip() == 'promoted-alive'
        ui.capture(promoted, artifacts/'promoted.png')
        ui.close(p,promoted,True)
        p = None
        # Restore the earlier two-window layout from this isolated fixture.
        session.write_bytes(state)
        p, first = ui.launch(exe,profile,[])
        ui.wait_until(lambda: len(windows(p.pid)) == 2)
        assert not ui.descendants(p.pid), 'Restore must not start any shells'
        restored = ui.wait_until(lambda: saved([2,1]))
        assert all(not w['layout']['history_open'] for w in restored['windows'])
        # Closing one restored window must leave the other usable.
        other = next(hwnd for hwnd in windows(p.pid) if hwnd != first)
        ui.u.PostMessageW(first, 0x0010, 0, 0)
        ui.wait_until(lambda: len(windows(p.pid)) == 1)
        assert p.poll() is None
        other = windows(p.pid)[0]
        focus(other)
        ui.close(p,other,False)
        p = None
        print({'mouse_detach_merge_cancel':'PASS','live_shell':'PASS','launch_forwarding':'PASS','multiwindow_restore_close':'PASS','artifacts':str(artifacts)})
    finally:
        mouse(4)
        if p is not None and p.poll() is None:
            p.terminate(); p.wait(timeout=10)
        if p is not None:
            (artifacts/'stderr.txt').write_bytes(p.communicate()[1])
        if previous:
            ui.u.SetForegroundWindow(previous)


if __name__ == '__main__':
    main()

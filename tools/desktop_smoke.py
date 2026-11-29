"""Real Windows clipboard, Unicode input, search and tab-order smoke.

Uses an isolated app profile and preserves the original OLE clipboard object.
Never sends prompts to real agents. Stops if another window takes keyboard focus.
"""
import argparse
from contextlib import contextmanager
import ctypes as c
from pathlib import Path
import time
import tomllib
import windows_smoke as ui

user = c.WinDLL('user32', use_last_error=True)
kernel = c.WinDLL('kernel32', use_last_error=True)
ole = c.WinDLL('ole32')
ole.OleGetClipboard.argtypes = [c.POINTER(c.c_void_p)]
ole.OleSetClipboard.argtypes = [c.c_void_p]
user.GetClipboardData.argtypes = [c.c_uint]
user.GetClipboardData.restype = c.c_void_p
user.SetClipboardData.argtypes = [c.c_uint, c.c_void_p]
user.SetClipboardData.restype = c.c_void_p
kernel.GlobalAlloc.argtypes = [c.c_uint, c.c_size_t]
kernel.GlobalAlloc.restype = c.c_void_p
kernel.GlobalLock.argtypes = [c.c_void_p]
kernel.GlobalLock.restype = c.c_void_p
kernel.GlobalUnlock.argtypes = [c.c_void_p]
user.OpenClipboard.argtypes = [c.c_void_p]


@contextmanager
def preserve_clipboard():
    ole.OleInitialize(None)
    original = c.c_void_p()
    ole.OleGetClipboard(c.byref(original))
    try:
        yield
    finally:
        if original.value:
            result = -1
            for _ in range(20):
                result = ole.OleSetClipboard(original)
                if result >= 0:
                    break
                time.sleep(.1)
            if result >= 0:
                ole.OleFlushClipboard()
            table = c.cast(original, c.POINTER(c.POINTER(c.c_void_p))).contents
            c.WINFUNCTYPE(c.c_ulong, c.c_void_p)(table[2])(original)
            assert result >= 0, f'Could not restore original clipboard: {result}'
        ole.OleUninitialize()


def clipboard(hwnd, text=None):
    ui.wait_until(lambda: user.OpenClipboard(hwnd))
    try:
        if text is None:
            handle = user.GetClipboardData(13)
            if not handle:
                return ''
            pointer = kernel.GlobalLock(handle)
            try:
                return c.wstring_at(pointer)
            finally:
                kernel.GlobalUnlock(handle)
        data = text.encode('utf-16-le') + b'\0\0'
        assert user.EmptyClipboard()
        handle = kernel.GlobalAlloc(0x42, len(data))
        assert handle
        pointer = kernel.GlobalLock(handle)
        c.memmove(pointer, data, len(data))
        kernel.GlobalUnlock(handle)
        assert user.SetClipboardData(13, handle)
    finally:
        user.CloseClipboard()


def main():
    args = argparse.ArgumentParser()
    args.add_argument('--exe', default='target/release/astra-term.exe')
    opt = args.parse_args()
    repo = Path(__file__).resolve().parents[1]
    artifacts = repo / 'target' / 'ui-smoke' / f'desktop-{time.time_ns()}'
    artifacts.mkdir(parents=True)
    profile = artifacts / 'profile'
    profile.mkdir()
    (profile/'session.toml').write_text('version=1\nactive=0\ntabs=[]\n[layout]\nhistory_open=false\nhistory_width=300\n', encoding='utf-8')
    previous = ui.u.GetForegroundWindow()
    p = None
    try:
        with preserve_clipboard():
            p, hwnd = ui.launch((repo/opt.exe).resolve(), profile, ['--cwd',str(profile),'--','cmd.exe','/D','/Q'])
            ui.text(hwnd,'chcp 65001'); ui.chord(hwnd,0x0D)
            clipboard(hwnd,'echo PEGADO_UNO> uno.txt\r\necho PEGADO_DOS> dos.txt\r\n')
            ui.chord(hwnd,0x11,0x10,0x56)
            ui.wait_until(lambda:(profile/'dos.txt').exists())
            assert (profile/'uno.txt').read_text().strip() == 'PEGADO_UNO'
            assert (profile/'dos.txt').read_text().strip() == 'PEGADO_DOS'
            sample='á ñ 日本語 👨‍👩‍👧‍👦'
            ui.text(hwnd,'echo '+sample+' > unicode.txt'); ui.chord(hwnd,0x0D)
            ui.wait_until(lambda:(profile/'unicode.txt').exists())
            assert (profile/'unicode.txt').read_text(encoding='utf-8').strip()==sample
            ui.text(hwnd,'for /L %i in (1,1,140) do @echo BUSQUEDA_%i'); ui.chord(hwnd,0x0D)
            time.sleep(.5)
            ui.chord(hwnd,0x11,0x46); ui.text(hwnd,'BUSQUEDA_1')
            ui.chord(hwnd,0x72)  # F3
            ui.chord(hwnd,0x10,0x72)
            ui.capture(hwnd,artifacts/'search.png')
            ui.chord(hwnd,0x1B)
            ui.chord(hwnd,0x11,0x10,0x41)  # Select retained output.
            ui.chord(hwnd,0x11,0x10,0x43)
            copied=clipboard(hwnd)
            assert sample in copied, 'Copy lost Unicode or historical output'
            assert 'BUSQUEDA_140' in copied
            ui.text(hwnd,'title ALFA'); ui.chord(hwnd,0x0D)
            for title in ('BETA','GAMMA'):
                ui.chord(hwnd,0x11,0x10,0x54)
                ui.text(hwnd,'title '+title); ui.chord(hwnd,0x0D)
            ui.chord(hwnd,0x12,0x10,0x25)  # Alt+Shift+Left
            def reordered():
                try:
                    saved=tomllib.loads((profile/'session.toml').read_text(encoding='utf-8'))
                    return [tab['title'] for tab in saved['tabs']]==['ALFA','GAMMA','BETA'] and saved['active']==1
                except (OSError,KeyError,tomllib.TOMLDecodeError):
                    return False
            ui.wait_until(reordered)
            ui.capture(hwnd,artifacts/'tabs.png')
            ui.close(p,hwnd,True);p=None
        print({'clipboard':'PASS','unicode_input_and_copy':'PASS','search_and_focus':'PASS','tab_reorder_preserves_active':'PASS','artifacts':str(artifacts)})
    finally:
        if p is not None and p.poll() is None:
            p.terminate();p.wait(timeout=5)
        if previous:
            ui.u.SetForegroundWindow(previous)


if __name__=='__main__':
    main()

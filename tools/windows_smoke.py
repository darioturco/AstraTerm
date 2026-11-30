"""Windows UI smoke. Requires Python 3.11+, Pillow and an interactive desktop.
Uses its own isolated profile and sends keys only while its own window is foreground.
Run: python tools/windows_smoke.py [--exe target/release/astra-term.exe]
"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
from pathlib import Path
import subprocess
import time
import tomllib
from PIL import Image

u = c.WinDLL('user32', use_last_error=True)
g = c.WinDLL('gdi32', use_last_error=True)
PTR = c.c_size_t
class KEY(c.Structure):
    _fields_ = [('vk',w.WORD),('scan',w.WORD),('flags',w.DWORD),('time',w.DWORD),('extra',PTR)]
class MOUSE(c.Structure):
    _fields_ = [('dx',w.LONG),('dy',w.LONG),('data',w.DWORD),('flags',w.DWORD),('time',w.DWORD),('extra',PTR)]
class UNION(c.Union):
    _fields_ = [('key',KEY),('mouse',MOUSE)]
class INPUT(c.Structure):
    _fields_ = [('kind',w.DWORD),('payload',UNION)]
CALLBACK = c.WINFUNCTYPE(w.BOOL,w.HWND,w.LPARAM)
u.GetWindowThreadProcessId.argtypes=[w.HWND,c.POINTER(w.DWORD)]
u.GetWindowTextW.argtypes=[w.HWND,w.LPWSTR,c.c_int]
u.GetWindowRect.argtypes=[w.HWND,c.POINTER(w.RECT)]
u.PostMessageW.argtypes=[w.HWND,w.UINT,w.WPARAM,w.LPARAM]
u.SetForegroundWindow.argtypes=[w.HWND]
u.GetForegroundWindow.restype=w.HWND
u.AttachThreadInput.argtypes=[w.DWORD,w.DWORD,w.BOOL]
u.BringWindowToTop.argtypes=[w.HWND]
u.ShowWindow.argtypes=[w.HWND,c.c_int]
u.SendInput.argtypes=[w.UINT,c.POINTER(INPUT),c.c_int]
u.GetWindowDC.argtypes=[w.HWND];u.GetWindowDC.restype=w.HDC
u.PrintWindow.argtypes=[w.HWND,w.HDC,w.UINT]
u.ReleaseDC.argtypes=[w.HWND,w.HDC]
u.SetWindowPos.argtypes=[w.HWND,w.HWND,c.c_int,c.c_int,c.c_int,c.c_int,w.UINT]
g.CreateCompatibleDC.argtypes=[w.HDC];g.CreateCompatibleDC.restype=w.HDC
g.CreateCompatibleBitmap.argtypes=[w.HDC,c.c_int,c.c_int];g.CreateCompatibleBitmap.restype=w.HBITMAP
g.SelectObject.argtypes=[w.HDC,w.HANDLE];g.SelectObject.restype=w.HANDLE
g.GetBitmapBits.argtypes=[w.HBITMAP,w.LONG,c.c_void_p]
g.DeleteObject.argtypes=[w.HANDLE];g.DeleteDC.argtypes=[w.HDC]

k=c.WinDLL('kernel32',use_last_error=True)
k.CreateToolhelp32Snapshot.argtypes=[w.DWORD,w.DWORD];k.CreateToolhelp32Snapshot.restype=w.HANDLE
k.Process32FirstW.argtypes=[w.HANDLE,c.c_void_p];k.Process32NextW.argtypes=[w.HANDLE,c.c_void_p]
k.OpenProcess.argtypes=[w.DWORD,w.BOOL,w.DWORD];k.OpenProcess.restype=w.HANDLE
k.WaitForSingleObject.argtypes=[w.HANDLE,w.DWORD];k.CloseHandle.argtypes=[w.HANDLE]
class PROCESS(c.Structure):
    _fields_=[('size',w.DWORD),('usage',w.DWORD),('pid',w.DWORD),('heap',PTR),('module',w.DWORD),('threads',w.DWORD),('parent',w.DWORD),('priority',w.LONG),('flags',w.DWORD),('name',w.WCHAR*260)]
def descendants(pid):
    snapshot=k.CreateToolhelp32Snapshot(2,0);assert snapshot!=w.HANDLE(-1).value
    try:
        entry=PROCESS();entry.size=c.sizeof(entry);edges=[]
        more=k.Process32FirstW(snapshot,c.byref(entry))
        while more:
            edges.append((entry.pid,entry.parent));more=k.Process32NextW(snapshot,c.byref(entry))
        result={pid}
        while True:
            before=len(result);result.update(child for child,parent in edges if parent in result)
            if len(result)==before:break
        return result-{pid}
    finally:k.CloseHandle(snapshot)

def wait_until(predicate, seconds=15):
    deadline=time.monotonic()+seconds
    while time.monotonic()<deadline:
        result=predicate()
        if result:return result
        time.sleep(.05)
    raise AssertionError('Timed out waiting for UI condition')

def window(pid):
    found=[]
    @CALLBACK
    def collect(hwnd,_):
        owner=w.DWORD();u.GetWindowThreadProcessId(hwnd,c.byref(owner))
        if owner.value==pid:
            title=c.create_unicode_buffer(256);u.GetWindowTextW(hwnd,title,256)
            if title.value.startswith('AstraTerm') and u.IsWindowVisible(hwnd):found.append(hwnd)
        return True
    u.EnumWindows(collect,0)
    return found[0] if found else None

def key(hwnd,vk,up=False,scan=0,unicode=False):
    if not up:
        foreground=u.GetForegroundWindow()
        title=c.create_unicode_buffer(256)
        u.GetWindowTextW(foreground,title,256)
        assert foreground==hwnd,f'Focus changed to {title.value!r}; refusing to send keys'
    event=INPUT(1,UNION(key=KEY(vk,scan,(2 if up else 0)|(4 if unicode else 0),0,0)))
    assert u.SendInput(1,c.byref(event),c.sizeof(event))==1,'SendInput failed'

def chord(hwnd,*keys):
    down=[]
    try:
        for vk in keys:key(hwnd,vk);down.append(vk)
        time.sleep(.05)
    finally:
        for vk in reversed(down):key(hwnd,vk,up=True)
    time.sleep(.15)

def text(hwnd,value):
    encoded=value.encode('utf-16-le')
    for i in range(0,len(encoded),2):
        code=int.from_bytes(encoded[i:i+2],'little')
        key(hwnd,0,scan=code,unicode=True);key(hwnd,0,up=True,scan=code,unicode=True)
    time.sleep(.1)

def capture(hwnd,path):
    rect=w.RECT();u.GetWindowRect(hwnd,c.byref(rect));width=rect.right-rect.left;height=rect.bottom-rect.top
    dc=u.GetWindowDC(hwnd);mem=g.CreateCompatibleDC(dc);bitmap=g.CreateCompatibleBitmap(dc,width,height);old=g.SelectObject(mem,bitmap)
    try:
        assert u.PrintWindow(hwnd,mem,2)
        buf=c.create_string_buffer(width*height*4);g.GetBitmapBits(bitmap,len(buf),buf)
        Image.frombuffer('RGB',(width,height),buf.raw,'raw','BGRX',0,1).save(path)
    finally:
        g.SelectObject(mem,old);g.DeleteObject(bitmap);g.DeleteDC(mem);u.ReleaseDC(hwnd,dc)

def launch(exe,profile,command):
    info=subprocess.STARTUPINFO();info.dwFlags=subprocess.STARTF_USESHOWWINDOW;info.wShowWindow=0
    p=subprocess.Popen([str(exe),'--config-dir',str(profile),*command],startupinfo=info,creationflags=subprocess.CREATE_NO_WINDOW,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    try:
        hwnd=wait_until(lambda:window(p.pid))
        time.sleep(.6)
        if p.poll() is not None:raise RuntimeError(p.communicate()[1].decode(errors='replace'))
        u.ShowWindow(hwnd,5)
        foreground=u.GetForegroundWindow()
        other=u.GetWindowThreadProcessId(foreground,None) if foreground else 0
        current=c.WinDLL('kernel32').GetCurrentThreadId()
        attached=other and u.AttachThreadInput(current,other,True)
        try:u.BringWindowToTop(hwnd);u.SetForegroundWindow(hwnd)
        finally:
            if attached:u.AttachThreadInput(current,other,False)
        def focused():
            if p.poll() is not None:raise RuntimeError(p.communicate()[1].decode(errors='replace'))
            return u.GetForegroundWindow()==hwnd
        wait_until(focused)
        time.sleep(.3)
        return p,hwnd
    except BaseException:
        if p.poll() is None:p.terminate();p.wait(timeout=5)
        raise

def close(p,hwnd,running):
    u.PostMessageW(hwnd,0x0010,0,0)
    if running:
        time.sleep(.3);chord(hwnd,0x11,0x0D)
    p.wait(timeout=10);assert p.returncode==0

def main():
    args=argparse.ArgumentParser();args.add_argument('--exe',default='target/release/astra-term.exe');opt=args.parse_args()
    root=Path(__file__).resolve().parents[1];exe=(root/opt.exe).resolve()
    artifacts=root/'target'/'ui-smoke';artifacts.mkdir(parents=True,exist_ok=True)
    profile=artifacts/f'profile-{time.time_ns()}';profile.mkdir()
    (profile/'config.toml').write_text('font_size = 18.0\n',encoding='utf-8')
    previous=u.GetForegroundWindow();p=None;hwnd=None
    try:
        start=time.monotonic()
        p,hwnd=launch(exe,profile,['--cwd',str(profile),'--','cmd.exe','/D','/Q'])
        startup=time.monotonic()-start
        text(hwnd,'echo INPUT_GUI_OK> input.txt');chord(hwnd,0x0D)
        wait_until(lambda:(profile/'input.txt').exists())
        assert (profile/'input.txt').read_text().strip()=='INPUT_GUI_OK'
        text(hwnd,'echo Unicode: \u65e5\u672c\u8a9e e\u0301 \U0001f642');chord(hwnd,0x0D)
        for _ in range(2):chord(hwnd,0x11,0x10,0x54)
        session_path=profile/'session.toml'
        def three_tabs():
            try:return len(tomllib.loads(session_path.read_text(encoding='utf-8'))['tabs'])==3
            except (OSError,KeyError,tomllib.TOMLDecodeError):return False
        wait_until(three_tabs)
        chord(hwnd,0x11,0x09)
        text(hwnd,'echo FIRST_TAB_OK> first.txt');chord(hwnd,0x0D)
        wait_until(lambda:(profile/'first.txt').exists())
        rect=w.RECT();u.GetWindowRect(hwnd,c.byref(rect));u.SetWindowPos(hwnd,0,rect.left,rect.top,850,550,0x0004|0x0010)
        time.sleep(.3);capture(hwnd,artifacts/'tabs.png')
        handles=[k.OpenProcess(0x00100000,False,pid) for pid in descendants(p.pid)]
        handles=[handle for handle in handles if handle]
        assert handles,'Expected live shell descendants'
        try:
            close(p,hwnd,True);p=None
            assert all(k.WaitForSingleObject(handle,5000)==0 for handle in handles),'A terminal descendant survived window close'
        finally:
            for handle in handles:k.CloseHandle(handle)
        saved=tomllib.loads(session_path.read_text(encoding='utf-8'));assert len(saved['tabs'])==3
        p,hwnd=launch(exe,profile,[]);capture(hwnd,artifacts/'restored.png')
        assert not descendants(p.pid),'Restoration unexpectedly launched a process'
        # Restored tabs contain specs only; a running shell must not rewrite this marker.
        assert (profile/'input.txt').read_text().strip()=='INPUT_GUI_OK'
        close(p,hwnd,False);p=None
        print(json.dumps({'startup_to_focus_seconds':round(startup,3),'keyboard':'PASS','tabs':3,'resize':'PASS','window_close':'PASS','restore':'PASS','artifacts':str(artifacts)}))
    finally:
        if p is not None and p.poll() is None:p.terminate();p.wait(timeout=5)
        if previous:u.SetForegroundWindow(previous)
if __name__=='__main__':main()

"""Open the production installer on a new non-interactive desktop. No installation."""
import ctypes as c
import os
from pathlib import Path
import subprocess
import sys
import time
import uuid

import win32api
import win32con
import win32event
import win32gui
import win32process


def smoke(exe):
    user = c.WinDLL('user32', use_last_error=True)
    user.CreateDesktopW.restype = c.c_void_p
    user.CreateDesktopW.argtypes = [c.c_wchar_p,c.c_void_p,c.c_void_p,c.c_uint,c.c_uint,c.c_void_p]
    name = 'Smooth-Pro-Check-' + uuid.uuid4().hex
    desk = user.CreateDesktopW(name,None,None,0,0x10000000,None)
    if not desk:
        raise c.WinError(c.get_last_error())
    proc = None
    try:
        startup = win32process.STARTUPINFO()
        startup.lpDesktop = name
        proc, th, pid, _ = win32process.CreateProcess(str(exe),subprocess.list2cmdline([str(exe)]),
            None,None,False,0x08000000,None,str(exe.parent),startup)
        win32api.CloseHandle(th)
        found = {}

        @c.WINFUNCTYPE(c.c_int,c.c_void_p,c.c_void_p)
        def enum(hwnd,_):
            if win32process.GetWindowThreadProcessId(hwnd)[1]==pid and win32gui.IsWindowVisible(hwnd):
                found[hwnd] = win32gui.GetWindowText(hwnd)
            return 1

        end = time.monotonic()+15
        while time.monotonic()<end:
            found.clear()
            user.EnumDesktopWindows(c.c_void_p(desk), enum, None)
            for h,title in found.items():
                if title=='Smooth Pro · 应用中心' and win32gui.GetClassName(h).startswith('HwndWrapper'):
                    time.sleep(.9)
                    x,y,r,b=win32gui.GetWindowRect(h)
                    assert r-x>300 and b-y>250
                    print('Production WPF window:',title,r-x,b-y)
                    win32gui.PostMessage(h,win32con.WM_CLOSE,0,0)
                    assert win32event.WaitForSingleObject(proc,10000)==0
                    assert win32process.GetExitCodeProcess(proc)==0
                    return
            time.sleep(.1)
        raise AssertionError(f'Application failed to open ({found})')
    finally:
        if proc:
            if win32event.WaitForSingleObject(proc,0)!=0:
                win32api.TerminateProcess(proc,1)
            win32api.CloseHandle(proc)
        user.CloseDesktop(c.c_void_p(desk))


if __name__=='__main__':
    smoke(Path(sys.argv[1]).resolve(strict=True))

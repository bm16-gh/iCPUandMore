"""Finds the widget's window from outside. Shared by the checks."""
import ctypes
import time
from ctypes import wintypes

user = ctypes.windll.user32


def widget(pid):
    """The widget's window, if it's visible."""
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def look(h, _):
        owner, r = wintypes.DWORD(), wintypes.RECT()
        user.GetWindowThreadProcessId(h, ctypes.byref(owner))
        if owner.value == pid and user.IsWindowVisible(h):
            user.GetWindowRect(h, ctypes.byref(r))
            if r.right - r.left > 200:
                found.append(h)
        return True

    user.EnumWindows(look, 0)
    return found[0] if found else None


def until(test, seconds):
    end = time.time() + seconds
    while time.time() < end:
        if test():
            return True
        time.sleep(0.2)
    return False

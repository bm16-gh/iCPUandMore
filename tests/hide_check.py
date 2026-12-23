"""Hides the finished program, checks that its page is unloaded, then shows it again. Quit the widget before running this.

python tests/hide_check.py ["iCPU and More.exe"]
"""
import sys
import time
from pathlib import Path

import psutil

from window import until, user, widget

exe = sys.argv[1] if len(sys.argv) > 1 else str(Path(__file__).resolve().parent.parent / "iCPU and More.exe")
bad = 0


def ok(what, good, more=""):
    global bad
    bad += not good
    print("PASS" if good else "FAIL", what, more, flush=True)


def size(app):
    all_ = [app] + app.children(recursive=True)
    return len(all_), sum(p.memory_info().private for p in all_) / 2**20


if any(p.info["exe"] == exe for p in psutil.process_iter(["exe"])):
    sys.exit("The widget is running. Quit it from its menu first.")
app = psutil.Popen([exe])
try:
    ok("it appears", until(lambda: widget(app.pid), 40))
    time.sleep(2)
    print("     shown: %d processes, %.0f MB" % size(app))
    user.PostMessageW(widget(app.pid), 0x10, 0, 0)
    ok("closing the window hides it", until(lambda: not widget(app.pid), 5) and app.is_running())
    ok("its page is unloaded", until(lambda: size(app)[0] == 1, 45))
    print("     hidden: %d process, %.0f MB" % size(app))
    psutil.Popen([exe]).wait(20)
    ok("opening it again shows it", until(lambda: widget(app.pid), 30))
    user.PostMessageW(widget(app.pid), 0x10, 0, 0)
    time.sleep(3)
    psutil.Popen([exe]).wait(20)
    ok("and straight after hiding too", until(lambda: widget(app.pid), 5))
finally:
    for p in app.children(recursive=True) + [app]:
        try:
            p.kill()
        except psutil.Error:
            pass
sys.exit(bad > 0)

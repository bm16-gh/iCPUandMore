"""Quits the program and opens it again straight away, several times. It must appear every time. Quit the widget before running this.

python tests/restart_check.py ["iCPU and More.exe"]
"""
import sys
import time
from pathlib import Path

import psutil

from window import until, widget

exe = sys.argv[1] if len(sys.argv) > 1 else str(Path(__file__).resolve().parent.parent / "iCPU and More.exe")
if any(p.info["exe"] == exe for p in psutil.process_iter(["exe"])):
    sys.exit("The widget is running. Quit it from its menu first.")
bad, end = 0, time.time() + 60
while time.time() < end:
    app, began = psutil.Popen([exe]), time.time()
    good = until(lambda: widget(app.pid) or app.poll() is not None, 30) and app.poll() is None
    bad += not good
    print("PASS" if good else "FAIL", f"appeared after {time.time() - began:.1f} s", flush=True)
    # Only the program itself, as Quit does. Its browser processes notice and end a little later.
    if app.poll() is None:
        app.kill()
sys.exit(bad > 0)

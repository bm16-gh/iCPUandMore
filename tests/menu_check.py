"""Drives the real widget with its own menu's commands. It has its own data folder, so your settings aren't touched.

python tests/menu_check.py        Build first: cargo build, in src-tauri. It never moves your mouse or presses a key.
"""
import ctypes, json, os, shutil, subprocess, sys, tempfile, time
from ctypes import wintypes

from window import until, user, widget

ctypes.windll.shcore.SetProcessDpiAwareness(2)
ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
EXE = os.path.abspath(os.path.join(ROOT, "src-tauri", "target", "debug", "icpu-and-more.exe"))
TOPMOST, THROUGH = 0x8, 0x20
failed = []


def ok(what, passed, more=""):
    print("PASS" if passed else "FAIL", what, more, flush=True)
    if not passed:
        failed.append(what)


home = tempfile.mkdtemp(prefix="icpu-test-")
data = os.path.join(home, "data")
os.makedirs(data)
# As version 0.1.0 left it.
json.dump({"theme": "Abyss", "on_top": False, "position": [300, 200]}, open(os.path.join(data, "settings.json"), "w"))
app = subprocess.Popen([EXE], env={**os.environ, "ICPU_TEST_DATA": data}, stderr=subprocess.DEVNULL)


def pick(*ids):
    file = os.path.join(data, "menu.txt")
    until(lambda: not os.path.exists(file), 5)
    lines = [i if isinstance(i, str) else "set:" + json.dumps(i) for i in ids]
    open(file + ".new", "w").write("\n".join(lines))
    os.replace(file + ".new", file)


def box():
    r = wintypes.RECT()
    user.GetWindowRect(widget(app.pid), ctypes.byref(r))
    return r.left, r.top, r.right, r.bottom


def style(bit):
    return bool(user.GetWindowLongW(widget(app.pid), -20) & bit)


def work():
    class Info(ctypes.Structure):
        _fields_ = [("size", wintypes.DWORD), ("all", wintypes.RECT), ("work", wintypes.RECT), ("flags", wintypes.DWORD)]
    i = Info(ctypes.sizeof(Info))
    user.MonitorFromWindow.restype = ctypes.c_void_p
    user.GetMonitorInfoW(ctypes.c_void_p(user.MonitorFromWindow(widget(app.pid), 2)), ctypes.byref(i))
    return i.work


try:
    ok("it opens", until(lambda: widget(app.pid), 40))
    time.sleep(1)
    ok("where 0.1.0 left it, and not in front", box()[:2] == (300, 200) and not style(TOPMOST), str(box()))
    pick({"place": "front"})
    ok("Always in front", until(lambda: style(TOPMOST), 4))
    pick({"place": "behind"})
    ok("Behind other windows", until(lambda: not style(TOPMOST), 4))
    pick({"place": "front"})
    until(lambda: style(TOPMOST), 4)

    a = work()
    gap = round(16 * user.GetDpiForWindow(widget(app.pid)) / 96)
    near = lambda x, y: abs(x - y) <= 2
    edges = {
        "tl": lambda b: near(b[0], a.left + gap) and near(b[1], a.top + gap),
        "tr": lambda b: near(b[2], a.right - gap) and near(b[1], a.top + gap),
        "bl": lambda b: near(b[0], a.left + gap) and near(b[3], a.bottom - gap),
        "br": lambda b: near(b[2], a.right - gap) and near(b[3], a.bottom - gap),
    }
    for c, there in edges.items():
        pick({"corner": c})
        ok(f"pinned to {c}", until(lambda: there(box()), 4), str(box()))
    closed = box()
    pick("open")
    ok("Open list grows it away from the corner", until(lambda: box()[1] < closed[1] - 200 and edges["br"](box()), 6), str(box()))
    pick("close")
    ok("Close list puts it back", until(lambda: box() == closed, 6), str(box()))
    pick({"size": 150})
    ok("a bigger one stays in its corner", until(lambda: box()[0] < closed[0] - 100 and edges["br"](box()), 4), str(box()))
    pick({"size": 100}, {"view": "glance"})
    ok("so does Glance view", until(lambda: box()[0] > closed[0] + 50 and edges["br"](box()), 4), str(box()))
    # Something else moves it, as Windows does when a screen goes away.
    user.SetWindowPos(widget(app.pid), None, a.left + 400, a.top + 300, 0, 0, 0x15)
    ok("it goes back to its corner by itself", until(lambda: edges["br"](box()), 8), str(box()))
    pick({"view": "standard"})
    until(lambda: box() == closed, 4)
    pick({"corner": "free"})
    time.sleep(1)
    ok("unpinned, it stays where it is", box() == closed, str(box()))

    ok("the mouse reaches it", not style(THROUGH))
    pick({"click_through": True})
    ok("Click thru lets the mouse through", until(lambda: style(THROUGH), 4))
    pick("hide")
    ok("Hide widget", until(lambda: not widget(app.pid), 4))
    pick("hide")
    ok("Show widget", until(lambda: widget(app.pid), 6) and until(lambda: style(THROUGH), 4))
    pick({"click_through": False})
    ok("and off again", until(lambda: not style(THROUGH), 4))
    pick({"fade_opacity": 30, "fade": True}, "refresh")
    want = {"theme": "Abyss", "place": "front", "corner": "free", "position": list(closed[:2]), "fade_opacity": 30, "click_through": False}
    saved = lambda: json.load(open(os.path.join(data, "settings.json"), encoding="utf-8"))
    ok("it's all saved", until(lambda: {k: saved()[k] for k in want} == want and "on_top" not in saved(), 6), str(saved()))
    pick("quit")
    ok("Quit", until(lambda: app.poll() is not None, 10))
finally:
    app.kill()
    app.wait()
    time.sleep(1.5)
    shutil.rmtree(home, ignore_errors=True)
print("\n" + (f"{len(failed)} FAILED: {failed}" if failed else "All passed"))
sys.exit(bool(failed))

"""Checks the widget's page in Edge with made-up data. Nothing here touches a real process.

python tests/ui_check.py [folder for screenshots]
"""
import functools
import http.server
import os
import queue
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from playwright.sync_api import sync_playwright

UI = Path(__file__).resolve().parent.parent / "ui"
sys.stdout.reconfigure(encoding="utf-8")
SHOTS = Path(sys.argv[1]) if len(sys.argv) > 1 else None

# A stand-in for the app. window.data is the PC, window.calls is every command the page sent.
STUB = r"""
(() => {
  const GB = 2 ** 30;
  const ids = (from, n, cpu, gb, gpu) => Array.from({ length: n }, (_, i) => {
    const s = n === 1 ? 1 : i ? 0.5 / (n - 1) : 0.5;
    return { id: `${from + i * 148}-133${from}`, pid: from + i * 148, cpu: cpu * s, memory: gb * s * GB, committed: gb * s * GB * 1.3, gpu: i || !gpu ? null : gpu, frozen: false };
  });
  const program = (name, ...folders) => ({ name, frozen: false, folders: folders.map(([folder, ids]) => ({ folder, label: folder.split("\\").pop(), ids })) });
  const evil = `<img src=x onerror=window.hacked=1>`;
  window.settings = {
    theme: "Clean Slate", mode: "dark", view: "standard", emblem: true, busiest: true, order: ["cpu", "memory", "gpu"], off: [], lock_layout: true,
    place: "front", peek: true, corner: "free", lock_position: false, click_through: false, click_opacity: 50, size: 100, opacity: 100,
    fade: true, fade_opacity: 40, fade_after: 5, yellow: 75, red: 90, start_with_windows: false,
  };
  window.data = {
    ...settings, elevated: false,
    totals: { cpu: 61, cpu_level: 0, memory: 78, memory_level: 1, gpu: 58, gpu_level: 0 },
    under: { cpu: "UnrealEditor 35%", memory: "49.8 of 63.9 GB, chrome 13.5 GB", gpu: "UnrealEditor 58%" },
    programs: [
      program("node", ["C:\\Program Files\\nodejs", ids(17204, 18, .6, 1.4)]),
      program("UnrealEditor", ["C:\\Program Files\\Epic Games\\UE_5.6\\Engine\\Binaries\\Win64", ids(13240, 2, 35, 6.1, 57.6)]),
      program("python", ["C:\\Users\\me\\AppData\\Local\\Programs\\Python\\Python312", ids(30100, 3, 3, .4)], ["C:\\Program Files\\Blender Foundation\\Blender 4.5\\4.5\\python\\bin", ids(41200, 1, 1, .2)], [`C:\\${evil}`, ids(51200, 2, .4, .1)]),
      program("claude", ["C:\\Users\\me\\AppData\\Local\\AnthropicClaude", ids(43860, 28, 7, 5.7)]),
      program("rustc", ["C:\\Users\\me\\.cargo\\bin", ids(31728, 1, 5.4, .6)]),
      program("chrome", ["C:\\Program Files\\Google\\Chrome\\Application", ids(50764, 70, 4.3, 13.5, 4.1)]),
      program("EpicGamesLauncherWithAVeryLongName", ["C:\\Epic", ids(50024, 1, .6, .2, .1)]),
      program(evil, ["C:\\Temp", ids(60000, 2, .2, .1)]),
      program("Discord", ["C:\\Discord", ids(21944, 6, .4, .9)]),
    ],
    admin: { count: 33, cpu: 1.1, memory: 1.9 * GB, gpu: null, items: [
      { name: "Corsair.Service", pid: 28704, cpu: .6, memory: 1.1 * GB, gpu: null, note: null },
      { name: "RzSDKServer", pid: 9120, cpu: .2, memory: .1 * GB, gpu: null, note: null },
      { name: "vmmemWSL", pid: 6284, cpu: .3, memory: 1.2 * GB, gpu: null, note: "wsl --shutdown frees this memory" },
      ...Array.from({ length: 8 }, (_, i) => ({ name: `Service${i}`, pid: 7000 + i, cpu: 0, memory: 9e6, gpu: null, note: null })) ] },
    essentials: { count: 253, cpu: 5.1, memory: 5.6 * GB, gpu: .4 },
    other_cpu: 1.7, slow: [],
  };
  let told = { list: false, open: [] };
  const sum = (l, k) => l.reduce((t, x) => t + (x[k] ?? 0), 0);
  window.make = () => {
    const v = structuredClone(data);
    for (const p of v.programs) {
      const l = p.folders.flatMap((f) => f.ids);
      Object.assign(p, { count: l.length, cpu: sum(l, "cpu"), memory: sum(l, "memory"), gpu: sum(l, "gpu") || null });
      if (!told.open.includes(p.name)) p.folders = null;
    }
    if (!told.open.includes("Needs admin")) v.admin.items = null;
    return v;
  };
  window.calls = [];
  addEventListener('pointerdown', () => (window.downAt = performance.now()), true);
  window.reply = { question: null, close_it: null }; // a test can put a function here
  let token = 0;
  const heard = {};
  const app = {
    view: () => make(),
    showing: (a) => { told = a; },
    question: (a) => ({ token: ++token, title: a.id ? `Close ${a.name}, PID ${parseInt(a.id)}?` : `Close all ${a.name} PIDs?`, warnings: a.name === "claude" ? ["Also stops 5 terminals", "The widget was started from here"] : [] }),
    close_it: () => ({ message: "Closed it.", still_open: false }),
  };
  window.push = () => heard.view({ payload: make() });
  window.send = (name, payload) => heard[name]({ payload });
  window.__TAURI__ = {
    core: { invoke: async (name, args) => { calls.push([name, args, performance.now()]); return (reply[name] ?? app[name] ?? (() => null))(args); } },
    event: { listen: async (name, f) => { heard[name] = f; return () => {}; } },
  };
})();
"""

here = threading.local()  # each test's own results


def ok(what, good):
    here.lines.append(f"{'PASS' if good else 'FAIL'} {what}")


class Quiet(http.server.SimpleHTTPRequestHandler):
    extensions_map = {".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2", "": "application/octet-stream"}

    def log_message(self, *_):
        pass


class Page:
    """One fresh widget, with the shortcuts the tests share."""

    def __init__(self, browser, url, before="", real=False):
        self.p = browser.new_page(viewport={"width": 480, "height": 860})
        self.p.set_default_timeout(10000)
        self.errors = []
        self.p.on("pageerror", lambda e: self.errors.append(str(e)))
        # The page's clock only moves in wait(), so a busy PC can't turn a short hold into a long one.
        self.real = real
        if not real:
            self.p.clock.install(time=0)
        self.p.add_init_script(STUB + before)
        # The real page is transparent. A desktop colour makes the screenshots readable.
        self.p.goto(url)
        self.p.wait_for_selector("#card:not([hidden])")
        if not real:
            self.p.clock.pause_at(60_000)
        self.js("document.body.style.background = '#3a4250'")

    def js(self, code):
        return self.p.evaluate(code)

    def calls(self, name):
        return self.js(f"calls.filter((c) => c[0] === {name!r}).map((c) => c[1] ?? null)")

    def count(self, name):
        return len(self.calls(name))

    def asking(self):
        return self.p.locator(".ask").count() == 1

    def wait(self, ms):
        self.p.wait_for_timeout(ms) if self.real else self.p.clock.run_for(ms)

    def shot(self, name):
        if SHOTS:
            self.p.screenshot(path=str(SHOTS / f"{name}.png"))

    def program(self, name):
        return self.p.locator(f'[data-open="{name}"]')

    def start(self, *names, sort="cpu"):
        self.p.click(f"[data-sort={sort}]")
        for n in names:
            self.program(n).click()
            self.wait(40)
        return self

    def pid(self, pid):
        return self.p.locator(f'.p[data-id^="{pid}-"]')

    def ask(self, pid=13388, ready=True):
        self.pid(pid).locator(".c").click()
        if ready:
            self.wait(450)

    def middle(self, target):
        b = (self.p.locator(target) if isinstance(target, str) else target).bounding_box()
        return b["x"] + b["width"] / 2, b["y"] + b["height"] / 2

    def press(self, ms=0):
        x, y = self.middle(".hold")
        self.p.mouse.move(x, y)
        self.p.mouse.down()
        self.wait(ms)
        return x, y

    def hold(self, ms):
        self.press(ms)
        self.p.mouse.up()

    def rows(self):
        return self.js("""[...document.querySelectorAll('#list > *, #admin > *')].map((n) => `${n.dataset.open ?? n.dataset.id ?? n.className} ${n.getBoundingClientRect().top}`)""")

    def leave(self):
        self.p.mouse.move(470, 850)

    def done(self):
        ok(f"no page errors {self.errors or ''}", not self.errors)
        self.p.close()


REORDER = "data.programs.find((p) => p.name === 'rustc').folders[0].ids[0].cpu = 80;"


def opening(new):
    g = new()
    ok("closed at first", not g.p.locator("#open").is_visible() and g.p.locator("#card").bounding_box()["width"] == 450)
    first = g.calls("fit")
    ok("fit called at the start", first and first[-1]["width"] == 450)
    g.shot("1-closed")
    g.p.click("[data-sort=cpu]")
    g.wait(60)
    ok("fit called on open", g.calls("fit")[-1] == g.js("({width: card.offsetWidth, height: card.offsetHeight})") and g.calls("fit")[-1]["width"] == 450)
    ok("showing called on open", g.calls("showing")[-1] == {"list": True, "open": []})
    ok("no close control on closed programs", g.p.locator(".c, .all").count() == 0)
    ok("sorted by CPU", g.p.locator("#list > *").first.get_attribute("data-open") == "UnrealEditor")
    g.shot("2-open")
    g.program("UnrealEditor").click()
    g.wait(60)
    ok("showing names the open program", g.calls("showing")[-1] == {"list": True, "open": ["UnrealEditor"]})
    ok("PIDs shown", g.p.locator(".p[data-id]").count() == 2 and g.program("UnrealEditor").get_attribute("aria-expanded") == "true")
    g.program("rustc").click()
    g.wait(40)
    ok("one PID has no Close all", g.p.locator(".all").count() == 1)
    before = g.p.inner_text("#card")
    g.p.click("#essentials .r")
    g.wait(40)
    ok("System Essentials doesn't open", g.p.inner_text("#card") == before and g.p.locator("#essentials button").count() == 0)
    g.p.click("[data-sort=memory]")
    ok("another figure sorts again", g.p.locator("#list > *").first.get_attribute("data-open") == "chrome")
    g.p.click("[data-sort=memory]")
    g.wait(60)
    ok("fit called on close", g.calls("fit")[-1] == first[-1])
    ok("showing called on close", g.calls("showing")[-1] == {"list": False, "open": []})
    g.done()


def clicks(new):
    g = new().start("UnrealEditor")
    c = g.pid(13388).locator(".c")
    c.hover()
    g.shot("3-pids")
    c.dblclick()
    g.wait(60)
    ok("double-click on Close cancels", not g.asking() and g.count("question") == 1 and g.count("cancel") >= 1)
    x, y = g.middle(".all")
    g.p.mouse.dblclick(x, y)
    g.wait(60)
    ok("double-click on Close all cancels", not g.asking() and g.count("question") == 2)
    for edge in (1, -1):
        b = g.p.locator(".all").bounding_box()
        g.p.mouse.dblclick(b["x"] + (1 if edge > 0 else b["width"] - 1), b["y"] + (1 if edge > 0 else b["height"] - 1))
        g.wait(40)
        ok("the same at the button's very edge", not g.asking())
    g.program("UnrealEditor").click()
    g.program("claude").click()
    g.wait(40)
    q = g.p.locator(".all")
    q.scroll_into_view_if_needed()
    q.dblclick()
    g.wait(60)
    ok("the same at the bottom of the scrolled list, with warnings", not g.asking())
    q.click()
    g.wait(40)
    g.shot("4-warnings")
    b = g.p.locator(".no").bounding_box()
    x, y = g.middle(".no")
    ok("the whole question is in view", b["y"] + b["height"] <= g.js("document.getElementById('list').getBoundingClientRect().bottom"))
    g.p.mouse.click(x, y)
    x, y = g.middle(q)
    for _ in range(8):
        g.p.mouse.click(x, y)
    ok("8 fast clicks close nothing", g.count("close_it") == 0)
    g.done()

    g = new("window.reply.question = () => new Promise((r) => (window.answer = () => r({token: 9, title: 'Late', warnings: []})));").start("UnrealEditor")
    g.pid(13388).locator(".c").dblclick()
    ok("double-click cancels before the app answers", not g.asking())
    n = g.count("cancel")
    g.js("answer(); 0")
    g.wait(30)
    ok("a late answer is cancelled too", not g.asking() and g.count("cancel") == n + 1)
    g.done()


def holding(new):
    g = new().start("UnrealEditor")
    g.ask(ready=False)
    folder = g.js("data.programs[1].folders[0].folder")
    ok("question gets the right PID", g.calls("question") == [{"name": "UnrealEditor", "folder": folder, "id": "13388-13313240", "force": False}])
    ok("the title is the app's", g.p.inner_text(".ask p") == "Close UnrealEditor, PID 13388?")
    g.hold(1150)
    ok("a hold begun in the first 0.4 s does nothing", g.count("close_it") == 0 and g.asking())
    g.hold(500)
    ok("a short hold does nothing", g.count("close_it") == 0 and g.asking())
    x, y = g.press(400)
    g.p.mouse.move(x, y + 90)
    g.wait(50)
    g.p.mouse.move(x, y)
    g.wait(900)
    g.p.mouse.up()
    g.wait(30)
    ok("sliding off and back does nothing", g.count("close_it") == 0 and g.asking())

    def again():  # a question only lasts 10 seconds
        g.p.keyboard.press("Escape")
        g.ask()

    again()
    for event in ("pointercancel", "lostpointercapture"):
        g.press(200)
        g.js(f"document.querySelector('.hold').dispatchEvent(new PointerEvent('{event}'))")
        g.wait(950)
        g.p.mouse.up()
        ok(f"{event} ends the hold", g.count("close_it") == 0 and g.asking())
    x, y = g.press(200)
    g.js(f"document.querySelector('.hold').dispatchEvent(new PointerEvent('pointermove', {{clientX: {x}, clientY: {y}, buttons: 0}}))")
    g.wait(950)
    g.p.mouse.up()
    ok("a missed release ends the hold", g.count("close_it") == 0 and g.asking())
    again()
    g.p.focus(".hold")
    for k in ("Enter", "Space"):
        g.p.keyboard.down(k)
        g.wait(1100 if k == "Space" else 50)
        g.p.keyboard.up(k)
    ok("Enter and Space do nothing", g.count("close_it") == 0 and g.asking())
    g.p.keyboard.press("Escape")

    g.ask()
    g.js("window.box = document.querySelector('.ask')")
    n = g.count("cancel")
    g.press(300)
    g.js(REORDER + "push(); push()")
    ok("a reading during the hold leaves it alone", g.js("box.isConnected && !!box.querySelector('.go')") and g.count("close_it") == 0)
    g.wait(650)
    ok("and doesn't finish it early", g.count("close_it") == 0)
    g.wait(150)
    token = g.js("calls.filter((c) => c[0] === 'question').length")
    ok("a full hold closes once", g.calls("close_it") == [{"token": token}])
    g.wait(300)
    g.p.mouse.up()
    g.wait(50)
    ok("still once after letting go", g.count("close_it") == 1 and g.count("cancel") == n and not g.asking())
    ok("the message is shown", g.p.inner_text("#say") == "Closed it.")
    g.done()

    g = new(real=True).start("UnrealEditor")
    g.ask()
    g.press(400)
    g.shot("5-holding")
    g.p.wait_for_function("calls.some((c) => c[0] === 'close_it')")
    g.p.mouse.up()
    took = g.js("calls.find((c) => c[0] === 'close_it')[2] - downAt")
    ok(f"with a real clock the hold takes a second ({took:.0f} ms)", took >= 990)
    g.done()


def force(new):
    g = new("window.reply.close_it = () => new Promise((r) => setTimeout(() => r({message: 'Still running, it may be asking you to save', still_open: true}), 250));").start("UnrealEditor")
    g.p.click(".all")
    g.wait(450)
    q = g.calls("question")[-1]
    ok("Close all sends its folder and no PID", q["id"] is None and q["folder"].endswith("Win64") and not q["force"])
    g.hold(1100)
    ok("says Closing…", g.p.inner_text(".job") == "Closing…")
    g.wait(300)
    ok("offers Force close", g.p.locator("[data-job=force]").is_visible())
    g.shot("6-still-running")
    g.p.dblclick("[data-job=force]")
    g.wait(50)
    ok("double-click on Force close cancels", not g.asking() and g.count("close_it") == 1)
    g.p.click("[data-job=force]")
    ok("Force close asks again", g.asking() and g.calls("question")[-1]["force"] is True and g.count("close_it") == 1)
    g.wait(450)
    g.shot("7-force")
    g.hold(300)
    ok("and needs its own hold", g.count("close_it") == 1)
    g.js("reply.close_it = null")
    g.hold(1100)
    ok("then closes once", g.count("close_it") == 2 and g.p.locator(".job").count() == 0)
    g.done()


def ways_out(new):
    g = new().start("UnrealEditor")
    ways = {
        "Cancel": lambda: g.p.click(".no"),
        "Escape": lambda: g.p.keyboard.press("Escape"),
        "a click on another row": lambda: g.program("rustc").click(),
        "a click outside the list": lambda: g.p.click("[data-sort=gpu]"),
        "losing focus": lambda: g.js("dispatchEvent(new Event('blur'))"),
        "hiding": lambda: g.js("Object.defineProperty(document, 'hidden', {value: true, configurable: true}); document.dispatchEvent(new Event('visibilitychange')); delete document.hidden"),
        "right-click": lambda: g.p.click(".say", button="right"),
    }
    for name, go in ways.items():
        g.ask(ready=False)
        n = g.count("cancel")
        go()
        g.wait(30)
        ok(f"{name} cancels and tells the app", not g.asking() and g.count("cancel") == n + 1)
    ok("a click elsewhere only cancels", g.program("rustc").get_attribute("aria-expanded") == "false" and g.p.locator("[data-sort=cpu]").get_attribute("aria-expanded") == "true")
    ok("right-click opens the app's menu", g.count("menu") == 1)
    g.ask()
    g.press(300)
    g.js("dispatchEvent(new Event('blur'))")
    g.wait(900)
    g.p.mouse.up()
    ok("losing focus during a hold closes nothing", g.count("close_it") == 0 and not g.asking())
    g.js("reply.question = () => { throw 'It has already ended.' }; 0")
    g.ask(ready=False)
    g.wait(30)
    ok("an error is shown", not g.asking() and g.p.inner_text("#say") == "It has already ended.")
    g.done()

    g = new()
    g.p.click("[data-sort=cpu]")
    g.program("UnrealEditor").click()
    g.pid(13388).locator(".c").click()
    g.wait(9000)
    there = g.asking()
    n = g.count("cancel")
    g.wait(1500)
    ok("the question goes after 10 seconds", there and not g.asking() and g.count("cancel") == n + 1)
    g.done()


def steady(new):
    # The app sends no programs until the list is open. The mouse can already be over it when they arrive.
    g = new("window.later = data.programs; data.programs = [];")
    g.js("reply.view = () => new Promise((r) => (window.give = () => r(make()))); 0")
    g.p.click("[data-sort=cpu]")
    g.p.hover("#list")
    g.wait(40)
    g.js("data.programs = later; give(); reply.view = null")
    g.wait(40)
    ok("programs appear even if the mouse got there first", g.p.locator("#list [data-open]").count() > 5)
    g.done()

    g = new().start("UnrealEditor")
    g.p.click('[data-open="Needs admin"]')
    g.wait(40)
    g.program("node").hover()
    before = g.rows()
    g.js("window.node = document.querySelector('[data-open=node]')")
    g.js(REORDER + """
      data.programs = data.programs.filter((p) => p.name !== 'Discord');
      data.programs.find((p) => p.name === 'UnrealEditor').folders[0].ids.pop();
      data.programs.push({ name: 'newcomer', frozen: false, folders: [{ folder: 'C:\\\\n', label: 'n', ids: [{ id: '1-1', pid: 1, cpu: 99, memory: 1e9, committed: 1e9, gpu: null, frozen: false }] }] });
      data.admin.items.reverse(); push()""")
    ok("rows don't move under the mouse", g.rows() == before)
    ok("figures still update", "80.0%" in g.program("rustc").inner_text())
    ended = g.pid(13388)
    ok("ended rows turn grey with no Close", "gone" in ended.get_attribute("class") and not ended.locator(".c").is_visible() and "gone" in g.program("Discord").get_attribute("class"))
    g.shot("8-ended")
    g.leave()
    g.wait(40)
    ok("rows catch up when the mouse leaves", g.p.locator("#list > *").first.get_attribute("data-open") == "newcomer" and g.program("Discord").count() == 0)
    ok("rows are moved, not made again", g.js("node === document.querySelector('[data-open=node]')"))
    g.program("claude").click()
    g.wait(40)
    g.leave()
    g.js("node.focus(); document.getElementById('list').scrollTop = 40; data.programs.find((p) => p.name === 'node').folders[0].ids[0].cpu = 90; push()")
    ok("focus and scroll survive a reorder", g.js("document.activeElement === node && document.getElementById('list').scrollTop === 40"))
    # With a question open the rows stay still wherever the mouse is.
    g.pid(13240).locator(".c").click()
    g.wait(40)
    g.leave()
    before = g.rows()
    g.js("data.programs.find((p) => p.name === 'chrome').folders[0].ids[0].cpu = 95; push()")
    ok("rows don't move while a question is open", g.rows() == before and g.asking())
    g.done()


def dragging(new):
    g = new()

    def drag(x, y, by=12, button="left"):
        n = g.count("drag")
        g.p.mouse.move(x, y)
        g.p.mouse.down(button=button)
        g.p.mouse.move(x + by, y)
        g.p.mouse.up(button=button)
        return g.count("drag") - n

    ok("the card's edge drags", drag(8, 60) == 1)
    ok("3 pixels doesn't", drag(8, 60, 3) == 0)
    ok("4 pixels does", drag(8, 60, 4) == 1)
    ok("the right button doesn't", drag(8, 60, button="right") == 0)
    ok("CPU, Memory and GPU do", all(drag(*g.middle(f"[data-sort={k}]")) == 1 for k in ("cpu", "memory", "gpu")))
    ok("and letting go there doesn't open the list", g.p.locator("#open").is_hidden())
    g.leave()
    g.js("document.querySelector('#card').dispatchEvent(new MouseEvent('mousedown', {bubbles: true, button: 0, buttons: 1})); document.querySelector('#card').dispatchEvent(new MouseEvent('mousemove', {bubbles: true, screenX: 50, buttons: 0}))")
    ok("moving with no button pressed doesn't", g.count("drag") == 5)
    if g.p.locator("#open").is_hidden():
        g.p.click("[data-sort=cpu]")
    g.program("UnrealEditor").click()
    g.wait(40)
    ok("the column headings drag", drag(*g.middle("#head")) == 1)
    spots = [g.program("claude"), g.pid(13240), g.pid(13388).locator(".c"), g.p.locator(".allb").first, g.p.locator(".all").first, '[data-open="Needs admin"]', "#essentials"]
    ok("rows and their buttons never drag", all(drag(*g.middle(s)) == 0 for s in spots))
    g.p.keyboard.press("Escape")
    g.ask()
    ok("the question never drags", drag(*g.middle(".ask p")) == 0 and drag(*g.middle(".no")) == 0)
    g.done()


def odd(new):
    g = new("data.slow = [{at: '14:02:11', why: 'CPU over 90%', busiest: 'rustc 41%, UnrealEditor 30%'}, {at: '13:58:40', why: 'UnrealEditor stopped responding', busiest: '<b>x</b> 12%'}]; data.programs[1].frozen = data.programs[1].folders[0].ids[0].frozen = true; data.totals.cpu = 93; data.totals.cpu_level = 2; data.totals.gpu = null; data.under.gpu = '';")
    ok("GPU is blank when unknown", g.p.inner_text("[data-sort=gpu] .n") == "")
    ok("levels colour the row", g.p.locator("[data-sort=cpu]").get_attribute("class") == "m l2" and g.p.locator("[data-sort=memory]").get_attribute("class") == "m l1")
    g.start("UnrealEditor", "python")
    ok("says what isn't responding", g.p.locator(".bad", has_text="Not responding").count() == 2)
    ok("a heading for each folder", g.p.locator(".folder").count() == 3 and g.p.locator(".folder .all:visible").count() == 2)
    g.shot("9-folders")
    g.p.locator(".folder .all:visible").first.click()
    q = g.calls("question")[-1]
    ok("a folder's Close all names that folder", q["name"] == "python" and q["folder"].endswith("Python312") and q["id"] is None)
    g.p.keyboard.press("Escape")
    ok("slow moments start collapsed", g.p.locator("#slow").is_visible() and not g.p.locator("#moments").is_visible())
    h = g.calls("fit")[-1]["height"]
    g.p.click(".slow")
    g.p.click('[data-open="Needs admin"]')
    g.wait(60)
    ok("and open", "CPU over 90%" in g.p.inner_text("#moments") and g.calls("fit")[-1]["height"] > h)
    ok("Needs admin is read only", g.p.locator("#admin .p").count() == 11 and g.p.locator("#admin button").count() == 0)
    g.p.locator("#list").evaluate("(n) => n.scrollTop = 9999")
    g.shot("10-admin-slow")
    ok("HTML in names is only text", g.js("!window.hacked && !document.querySelector('#open img, #moments b')") and g.p.locator("#list b", has_text="<img src=x").count() == 1)
    g.done()

    g = new("data.elevated = true; data.mode = 'light';").start("UnrealEditor", "python")
    ok("running as administrator shows no close controls", g.p.locator(".c:visible, .all:visible").count() == 0 and g.p.locator(".p[data-id]").count() == 8)
    ok("no Slow moments line when there are none", not g.p.locator("#slow").is_visible())
    g.shot("11-elevated-light")
    g.done()


def looks(new):
    g = new()
    solid = lambda: g.js("Number(card.style.opacity)")
    mouse = lambda what: g.js(f"document.documentElement.dispatchEvent(new MouseEvent('mouse{what}'))")
    put = lambda change: g.js(f"Object.assign(data, {change}); push()")
    mouse("enter")
    put("{opacity: 90}")
    g.wait(9000)
    ok("it doesn't fade while the mouse is on it", solid() == .9)
    mouse("leave")
    g.wait(4800)
    ok("nor just after", solid() == .9)
    g.wait(400)
    ok("then it fades", solid() == .4)
    g.js("push()")
    ok("new figures don't bring it back", solid() == .4)
    put("{fade_opacity: 30}")
    ok("choosing how faint shows it at once", solid() == .3)
    put("{opacity: 80}")
    ok("so does choosing how solid", solid() == .8)
    g.wait(5200)
    mouse("enter")
    ok("the mouse brings it back", solid() == .8)
    ok("the app is told where the mouse is", [c["over"] for c in g.calls("hover")] == [True, False, True])
    g.start("UnrealEditor").ask()
    ok("a question is always solid", solid() == 1)
    mouse("leave")
    g.wait(6000)
    ok("even with the mouse away", g.asking() and solid() == 1)
    g.p.keyboard.press("Escape")
    ok("and not after it", solid() == .8)
    put("{fade: false}")
    g.wait(9000)
    ok("fading can be off", solid() == .8)

    put("{click_through: true}")
    ok("click thru makes it fainter", solid() == .5)
    g.js("send('through', false)")
    ok("until Ctrl is held", solid() == .8)
    mouse("enter")
    g.js("send('through', true)")
    ok("and after", solid() == .5 and g.calls("hover")[-1] == {"over": False})
    put("{click_through: false}")

    g.js("send('list', false)")
    g.wait(40)
    ok("Close list closes it", g.p.locator("#open").is_hidden() and g.calls("showing")[-1]["list"] is False)
    g.js("send('list', true)")
    g.wait(40)
    ok("Open list opens it", g.p.locator("#open").is_visible() and g.calls("showing")[-1]["list"] is True)
    g.js("send('list', false)")

    put("{order: ['gpu', 'cpu', 'memory'], off: ['cpu']}")
    seen = lambda: g.js("[...document.querySelectorAll('.m')].filter((m) => m.offsetHeight).map((m) => m.dataset.sort)")
    ok("the figures follow the layout", seen() == ["gpu", "memory"])
    g.js("send('list', true)")
    ok("Open list sorts by one that shows", g.p.locator("[data-sort=gpu]").get_attribute("aria-expanded") == "true")
    g.js("send('list', false)")
    put("{order: ['cpu', 'memory', 'gpu'], off: [], busiest: false}")
    ok("the busiest programs can be hidden", g.p.locator(".m small:visible").count() == 0)
    g.shot("12-quiet")
    put("{busiest: true, emblem: false}")
    ok("so can the emblem", g.p.locator(".face img").is_hidden() and g.js("card.offsetWidth") == 450)
    g.shot("13-no-emblem")
    put("{emblem: true, view: 'glance'}")
    g.wait(60)
    size = g.calls("fit")[-1]
    ok("glance is smaller", size["width"] < 400 and size["height"] < 70)
    ok("and nothing in it is cut off", g.js("card.scrollWidth <= card.clientWidth"))
    g.shot("14-glance")
    put("{emblem: false}")
    g.shot("15-glance-no-emblem")
    g.p.click("[data-sort=cpu]")
    g.wait(60)
    ok("it still opens", g.js("card.offsetWidth") == 450 and g.p.locator("#list > *").count() > 3)
    g.shot("16-glance-open")
    g.done()


def main():
    if SHOTS:
        SHOTS.mkdir(parents=True, exist_ok=True)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(UI)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}/"

    began = time.monotonic()
    results = queue.Queue()

    def run(tests):
        here.lines = []
        with sync_playwright() as p:
            browser = p.chromium.launch(channel="msedge")
            for test in tests:
                here.lines.append(f"-- {test.__name__}")
                try:
                    test(functools.partial(Page, browser, url))
                except Exception as e:  # a missing element shouldn't hide the other results
                    ok(f"{test.__name__} ran to the end: {e}", False)
            results.put(here.lines)
            browser.close()

    halves = ((holding, clicks, opening), (looks,), (ways_out, force, steady, dragging, odd))
    with ThreadPoolExecutor(len(halves)) as pool:
        for tests in halves:
            pool.submit(run, tests)
        lines = []
        for _ in halves:
            lines += results.get(timeout=120)
        failed = sum(line.startswith("FAIL") for line in lines)
        print("\n".join(lines))
        print(f"\n{f'{failed} failed' if failed else 'all passed'} in {time.monotonic() - began:.0f} s", flush=True)
        # Edge can take over a minute to shut down on a busy PC. Playwright's own process sees to it after this one ends.
        os._exit(bool(failed))


if __name__ == "__main__":
    main()

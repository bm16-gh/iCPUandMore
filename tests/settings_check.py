"""Uses the real settings window. It has its own data folder and its own startup entry, so yours aren't touched.

python tests/settings_check.py [program] [folder for pictures]        Build first: cargo build, in src-tauri
"""
import json, os, shutil, subprocess, sys, tempfile, time, winreg
from playwright.sync_api import sync_playwright

from window import until, user, widget

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
EXE = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "src-tauri", "target", "debug", "icpu-and-more.exe"))
PICTURES = sys.argv[2] if len(sys.argv) > 2 else None
PORT, failed = 9418, []
RUN = r"Software\Microsoft\Windows\CurrentVersion\Run"


def ok(what, passed, more=""):
    print("PASS" if passed else "FAIL", what, more, flush=True)
    if not passed:
        failed.append(what)


def startup():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN) as k:
            return winreg.QueryValueEx(k, "iCPU and More test")[0]
    except FileNotFoundError:
        return None


def width(pid):
    from ctypes import byref, wintypes
    r = wintypes.RECT()
    user.GetWindowRect(widget(pid), byref(r))
    return r.right - r.left


home = tempfile.mkdtemp(prefix="icpu-test-")
data = os.path.join(home, "data")
os.makedirs(data)
moment = {"at": "2026-01-02 03:04:05", "why": "CPU over 90% for 10 seconds", "busiest": {"cpu": ["<img src=x onerror=window.hacked=1> 50.0%"], "gpu": []}}
json.dump([moment], open(os.path.join(data, "slow-moments.json"), "w"))
saved = lambda: json.load(open(os.path.join(data, "settings.json"), encoding="utf-8"))
app = subprocess.Popen([EXE], env={**os.environ, "ICPU_TEST_DATA": data, "ICPU_TEST_PORT": str(PORT), "ICPU_TEST_SETTINGS": "1"}, stderr=subprocess.DEVNULL)
try:
    with sync_playwright() as p:
        def connect():
            try:
                return p.chromium.connect_over_cdp(f"http://127.0.0.1:{PORT}")
            except Exception:
                return None

        b = None
        end = time.time() + 40
        while not b and time.time() < end:
            b = connect()
            time.sleep(0.3)
        pages = lambda: b.contexts[0].pages
        find = lambda name: next((g for g in pages() if g.url.endswith(name)), None)
        end = time.time() + 40
        while not (find("settings.html") and find(".localhost/")) and time.time() < end:
            pages()[0].wait_for_timeout(200) if pages() else time.sleep(0.2)
        g, w = find("settings.html"), find(".localhost/")
        errors = []
        g.on("pageerror", lambda e: errors.append(str(e)))
        g.wait_for_selector(".card", timeout=40000)
        w.wait_for_selector("#card:not([hidden])", timeout=40000)

        def wait(look, ms=6000):
            for _ in range(ms // 100):
                try:
                    if look():
                        return True
                except Exception:
                    pass
                g.wait_for_timeout(100)
            return False

        def shot(n):
            if PICTURES:
                g.screenshot(path=os.path.join(PICTURES, n + ".png"))

        def slide(label, value):
            g.get_by_label(label, exact=True).evaluate("(i, v) => { i.value = v; i.dispatchEvent(new Event('input')); }", str(value))

        tab = lambda n: g.click(f"nav button:text-is('{n}')")
        style = lambda page: page.evaluate("getComputedStyle(document.documentElement).getPropertyValue('--bg').trim()")

        # ---------- themes
        shot("settings-themes")
        ok("all ten themes are there", g.locator(".card").count() == 10)
        g.click(".card:has-text('Abyss')")
        g.click(".seg button:text-is('Light')")
        ok("a theme and a mode reach both windows", wait(lambda: style(g) == style(w) == "#eef6f7"), f"{style(g)} {style(w)}")
        ok("the chosen ones are marked", g.locator(".card[aria-pressed=true]").inner_text().endswith("Abyss") and g.locator(".seg [aria-pressed=true]").inner_text() == "Light")

        # ---------- widget
        tab("Widget")
        shot("settings-widget")
        before = until(lambda: widget(app.pid), 20) and width(app.pid)
        slide("Size", 125)
        ok("the widget grows", wait(lambda: abs(width(app.pid) - before * 1.25) < 4), f"{before} to {width(app.pid)}")
        ok("and nothing in it is cut off", wait(lambda: (x := w.evaluate("[innerWidth, innerHeight, card.offsetWidth, card.offsetHeight]")) and x[0] >= x[2] - 1 and x[1] >= x[3] - 1), str(w.evaluate("[innerWidth, innerHeight, card.offsetWidth, card.offsetHeight, devicePixelRatio]")))
        slide("Opacity", 60)
        ok("the widget fades", wait(lambda: w.evaluate("document.getElementById('card').style.opacity") == "0.6"))
        slide("Turn yellow at", 95)
        ok("red stays above yellow", wait(lambda: g.get_by_label("Turn red at").input_value() == "96"))
        slide("Turn yellow at", 30)
        slide("Turn red at", 31)
        ok("the widget uses the new levels", wait(lambda: w.locator(".m[data-sort=memory].l2").count() == 1))
        g.locator("h2:text-is('Window')").scroll_into_view_if_needed()
        shot("settings-widget-2")
        g.click("[aria-label='Start with Windows']")
        ok("Start with Windows adds this program", wait(lambda: startup() == f'"{EXE}"'), str(startup()))
        ok("and the switch shows it", wait(lambda: g.get_attribute("[aria-label='Start with Windows']", "aria-checked") == "true"))
        g.click("[aria-label='Lock position']")
        ok("changes are saved", wait(lambda: (x := saved()) and (x["theme"], x["mode"], x["size"], x["opacity"], x["lock_position"], x["start_with_windows"]) == ("Abyss", "light", 125, 60, True, True)))
        # A folder where the file should go makes saving fail.
        os.mkdir(os.path.join(data, "settings.tmp"))
        g.click("[aria-label='Lock position']")
        ok("it says so when saving fails", wait(lambda: "couldn’t be saved" in g.inner_text("#error")))
        os.rmdir(os.path.join(data, "settings.tmp"))
        ok("then saves once it can", wait(lambda: g.inner_text("#error") == "" and not saved()["lock_position"]))
        g.click("[aria-label='Lock position']")
        g.click("button:text-is('Restore…')")
        g.wait_for_timeout(300)
        ok("one click on Restore changes nothing", saved()["size"] == 125)
        g.click("button:text-is('Yes, restore')")
        ok("two restore everything", wait(lambda: (x := saved()) and (x["theme"], x["size"], x["yellow"], x["red"], x["lock_position"]) == ("Clean Slate", 100, 75, 90, False) and startup() is None))

        # ---------- layout
        tab("Layout")
        ok("a locked layout can't be changed", g.locator("[aria-label='Move CPU down']").is_disabled() and g.locator("[aria-label='Show GPU']").is_disabled())
        shot("settings-layout")
        g.click("[aria-label='Lock layout']")
        g.click("[aria-label='Move CPU down']")
        g.click("[aria-label='Show GPU']")
        seen = lambda: w.evaluate("[...document.querySelectorAll('.m')].filter((m) => m.offsetHeight).map((m) => m.dataset.sort)")
        ok("the widget follows the layout", wait(lambda: seen() == ["memory", "cpu"]), str(seen()))
        g.click("[aria-label='Show CPU']")
        ok("the last figure can't be hidden", wait(lambda: g.locator("[aria-label='Show Memory']").is_disabled()))

        # ---------- slow moments and about
        tab("Slow moments")
        ok("the saved slow moment is listed", wait(lambda: g.locator(".old", has_text="2026-01-02").count() == 1))
        g.locator(".old", has_text="2026-01-02").locator("summary").click()
        text = g.locator(".old", has_text="2026-01-02").inner_text()
        ok("it opens, and a name is only text", "<img src=x" in text and not g.evaluate("window.hacked"), repr(text[:200]))
        shot("settings-slow")
        g.click("button:text-is('Clear all…')")
        g.click("button:text-is('Yes, clear all')")
        ok("clearing removes it", wait(lambda: g.locator(".old", has_text="2026-01-02").count() == 0 and "2026-01-02" not in open(os.path.join(data, "slow-moments.json")).read()))
        tab("About")
        shot("settings-about")
        ok("About shows the version", "0.2.0" in g.inner_text("main"))
        ok("no page is wider than its window", g.evaluate("document.querySelector('main').scrollWidth <= document.querySelector('main').clientWidth"))

        # ---------- what each window may ask for
        call = lambda page, what, args="{}": page.evaluate(f"window.__TAURI__.core.invoke('{what}', {args}).then(() => 'allowed', (e) => String(e))")
        refused = lambda r: "not allowed" in r
        ok("the settings window can't see or close programs", all(refused(call(g, *x)) for x in [("view",), ("close_it", "{token:1}"), ("question", "{name:'x',force:true}")]))
        ok("the widget's page can't change settings", all(refused(call(w, *x)) for x in [("change", "{change:{size:75}}"), ("reset",), ("clear_slow",)]))
        ok("a wrong value is refused", call(g, "change", "{change:{size:'big'}}") != "allowed" and saved()["size"] == 100)
        ok("no errors in the page", not errors, str(errors or ""))
finally:
    app.kill()
    app.wait()
    time.sleep(1.5)
    shutil.rmtree(home, ignore_errors=True)
    if startup():
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN, 0, winreg.KEY_SET_VALUE) as k:
            winreg.DeleteValue(k, "iCPU and More test")
print("\n" + (f"{len(failed)} FAILED: {failed}" if failed else "All passed"))
sys.exit(bool(failed))

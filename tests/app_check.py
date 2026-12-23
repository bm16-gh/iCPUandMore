"""Drives the real app on Windows. It closes only copies of a harmless program that it started itself.

Run: python tests/app_check.py [program] [folder for pictures]
Build first: cargo build, in src-tauri. The test uses its own data folder, so your settings aren't touched.
"""
import json, os, shutil, subprocess, sys, tempfile, time
from playwright.sync_api import sync_playwright

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
EXE = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "src-tauri", "target", "debug", "icpu-and-more.exe"))
PICTURES = sys.argv[2] if len(sys.argv) > 2 else None
PORT, failed = 9417, []


def ok(what, passed, more=""):
    print("PASS" if passed else "FAIL", what, more)
    if not passed:
        failed.append(what)


def until(look, seconds=15):
    end = time.time() + seconds
    while True:
        try:
            if found := look():
                return found
        except Exception:
            pass
        if time.time() > end:
            return None
        time.sleep(0.2)


COST = r"""
$ids=@(ROOTPID); $all=Get-CimInstance Win32_Process | Select ProcessId,ParentProcessId
do { $n=$ids.Count; $ids=@($ids+($all | ? { $ids -contains $_.ParentProcessId }).ProcessId | Select -Unique) } while ($ids.Count -gt $n)
$a=@{}; Get-Process -Id $ids -EA 0 | % { $a[$_.Id]=$_.TotalProcessorTime.TotalMilliseconds }
Start-Sleep 14
Get-Process -Id $ids -EA 0 | % { '{0},{1},{2}' -f $_.Name,[math]::Round($_.PrivateMemorySize64/1MB,1),($_.TotalProcessorTime.TotalMilliseconds-$a[$_.Id]) }
"""


def cost(pid, state):
    out = subprocess.run(["powershell", "-NoProfile", "-Command", COST.replace("ROOTPID", str(pid))], capture_output=True, text=True).stdout
    rows = [r.split(",") for r in out.split()]
    mine = sum(float(r[2]) for r in rows if r[0] == "icpu-and-more")
    print(f"COST {state}: {sum(float(r[2]) for r in rows) / 140:.2f}% of one core ({mine / 140:.2f}% reading), {sum(float(r[1]) for r in rows):.0f} MB private, {len(rows)} processes")


home = tempfile.mkdtemp(prefix="icpu-test-")
name = f"icpudummy{os.getpid()}"
dummy = os.path.join(home, name + ".exe")
shutil.copy(os.path.join(os.environ["SystemRoot"], "System32", "ping.exe"), dummy)
start = lambda: subprocess.Popen([dummy, "-n", "300", "127.0.0.1"], stdout=subprocess.DEVNULL, creationflags=0x08000000)
dummies = [start() for _ in range(3)]
data = os.path.join(home, "data")
app = subprocess.Popen([EXE], env={**os.environ, "ICPU_TEST_DATA": data, "ICPU_TEST_PORT": str(PORT)})
try:
    with sync_playwright() as p:
        b = until(lambda: p.chromium.connect_over_cdp(f"http://127.0.0.1:{PORT}"), 25)
        if not b:
            sys.exit("The app's page never answered.")
        g = b.contexts[0].pages[0]
        errors = []
        g.on("pageerror", lambda e: errors.append(str(e)))
        g.wait_for_selector("[data-sort]", timeout=45000)  # the first start makes a new browser profile
        call = lambda what, args=None: g.evaluate("([w,a])=>window.__TAURI__.core.invoke(w,a).catch(e=>({error:String(e)}))", [what, args or {}])
        see = lambda: call("view")
        shot = lambda n: PICTURES and g.screenshot(path=os.path.join(PICTURES, n + ".png"))

        v = until(lambda: (x := see())["totals"]["gpu"] is not None and x["totals"]["cpu"] > 0 and x, 15) or see()
        t = v["totals"]
        ok("totals are filled in", 0 < t["cpu"] <= 100 and 0 < t["memory"] <= 100 and t["gpu"] is not None, json.dumps(t) + " " + json.dumps(v["under"]))
        ok("no program rows are sent while closed", v["programs"] == [])
        shot("closed")
        g.click("[data-sort=cpu]")
        v = until(lambda: (x := see())["programs"] and any(q["name"] == name for q in x["programs"]) and x, 8)
        ok("the open list has the dummy program", bool(v))
        names = {q["name"].lower() for q in v["programs"]}
        bad = names & {"explorer", "svchost", "csrss", "lsass", "winlogon", "dwm", "sihost", "ctfmon", "services", "wininit", "smss", "conhost", "msmpeng", "icpu-and-more"}
        ok("nothing Windows needs is in Programs", not bad, str(bad or ""))
        ok("every group has something in it", v["essentials"]["count"] > 50 and v["admin"]["count"] > 0, f'{sum(q["count"] for q in v["programs"])} programs, {v["admin"]["count"]} need admin, {v["essentials"]["count"]} essential')
        ok("PIDs are sent only for open programs", all(q["folders"] is None for q in v["programs"]))
        ok("asking to close explorer is refused", "error" in (call("question", {"name": "explorer", "folder": None, "id": None, "force": True}) or {}))
        ok("a made-up token is refused", "error" in (call("close_it", {"token": 999}) or {}))
        shot("open")

        row = g.locator(f'[data-open="{name}"]')
        row.scroll_into_view_if_needed()
        row.click()
        pid = dummies[0].pid
        one = g.locator(f'[data-id^="{pid}-"] .c')
        one.wait_for(state="attached", timeout=6000)
        one.scroll_into_view_if_needed()
        one.hover(force=True)
        one.dblclick(force=True)
        g.wait_for_timeout(400)
        ok("a double-click closes nothing", all(d.poll() is None for d in dummies))
        if g.locator(".ask").count():
            g.locator(".ask .no").click()
        g.mouse.move(5, 5)

        def hold(what, ms):
            c = g.locator(what)
            c.scroll_into_view_if_needed()
            c.hover(force=True)
            c.click(force=True)
            h = g.locator(".hold")
            h.wait_for(timeout=4000)
            g.wait_for_timeout(600)
            x = h.bounding_box()
            g.mouse.move(x["x"] + 20, x["y"] + 10)
            g.mouse.down()
            g.wait_for_timeout(ms // 2)
            shot("question")
            g.wait_for_timeout(ms // 2)
            g.mouse.up()

        hold(f'[data-id^="{pid}-"] .c', 500)
        ok("a short hold closes nothing", all(d.poll() is None for d in dummies))
        g.keyboard.press("Escape")
        g.wait_for_timeout(200)
        if g.locator(".ask .no").count():
            g.locator(".ask .no").click()
        hold(f'[data-id^="{pid}-"] .c', 1300)
        ok("a full hold closes that PID", until(lambda: dummies[0].poll() is not None, 8))
        ok("and only that one", all(d.poll() is None for d in dummies[1:]))
        g.mouse.move(5, 5)
        until(lambda: all(q["count"] == 2 for q in see()["programs"] if q["name"] == name), 8)
        g.wait_for_timeout(1500)
        asked = call("question", {"name": name, "folder": None, "id": None, "force": False})
        ok("the question says how many", "all 2" in asked.get("title", ""), asked.get("title", str(asked)))
        call("cancel")
        ok("a cancelled question can't be answered", "error" in (call("close_it", {"token": asked["token"]}) or {}) and all(d.poll() is None for d in dummies[1:]))
        asked = call("question", {"name": name, "folder": None, "id": None, "force": False})
        done = call("close_it", {"token": asked["token"]})
        ok("closing all closes the rest", until(lambda: all(d.poll() is not None for d in dummies), 8), json.dumps(done))
        ok("a question works only once", "error" in (call("close_it", {"token": asked["token"]}) or {}))
        ok("no errors in the page", not errors, str(errors or ""))
        shot("after")
        cost(app.pid, "list open")
        g.click("[data-sort=cpu]")
        cost(app.pid, "closed")
finally:
    for d in dummies:
        if d.poll() is None:
            d.kill()
    app.kill()
    app.wait()
    time.sleep(1.5)
    shutil.rmtree(home, ignore_errors=True)
print("\n" + (f"{len(failed)} FAILED: {failed}" if failed else "All passed"))
sys.exit(bool(failed))

"""Remakes the pictures in the README from the app's own pages, with made-up figures.

python docs/make_pictures.py        Needs: pip install -r tests/requirements.txt, and Microsoft Edge
"""
import base64
import functools
import http.server
import os
import sys
import threading
from pathlib import Path

from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "tests"))
from ui_check import STUB, UI, Quiet

def data_url(path, kind):
    return f"data:{kind};base64,{base64.b64encode(path.read_bytes()).decode()}"


# Ordinary programs only, in place of the awkward names the tests use, and an answer for the settings window.
DATA = """
{
  const GB = 2 ** 30;
  const program = (name, folder, n, cpu, gb, gpu) => ({ name, frozen: false, folders: [{ folder, label: folder.split("\\\\").pop(), ids: Array.from({ length: n }, (_, i) => {
    const s = n === 1 ? 1 : i ? 0.5 / (n - 1) : 0.5;
    const pid = 9000 + name.length * 1204 + i * 148;
    return { id: `${pid}-1`, pid, cpu: cpu * s, memory: gb * s * GB, committed: gb * s * GB * 1.3, gpu: i || !gpu ? null : gpu, frozen: false };
  }) }] });
  Object.assign(data, {
    fade: false, // the pictures are taken with no mouse on the page
    totals: { cpu: 46, cpu_level: 0, memory: 78, memory_level: 1, gpu: 58, gpu_level: 0 },
    under: { cpu: "blender 24%", memory: "24.9 of 31.9 GB, chrome 7.4 GB", gpu: "blender 52%" },
    programs: [
      program("blender", "C:\\\\Program Files\\\\Blender Foundation\\\\Blender 4.5", 1, 24.2, 5.1, 52.4),
      program("chrome", "C:\\\\Program Files\\\\Google\\\\Chrome\\\\Application", 31, 6.3, 7.4, 4.1),
      program("node", "C:\\\\Program Files\\\\nodejs", 4, 5.8, 1.3),
      program("Code", "C:\\\\Program Files\\\\Microsoft VS Code", 12, 2.9, 2.2, .6),
      program("Discord", "C:\\\\Discord", 6, .9, .8, .3),
      program("Spotify", "C:\\\\Spotify", 5, .5, .6),
    ],
    slow: [],
  });
  data.admin.count = 21; data.essentials.count = 184;
  const invoke = window.__TAURI__.core.invoke;
  window.__TAURI__.core.invoke = async (name, args) => name === "settings"
    ? { ...settings, version: "0.2.0", slow: [] }
    : invoke(name, args);
}
"""


STYLE = """
@font-face{font-family:Geist;src:url(%s);font-weight:100 900}
*{box-sizing:border-box;margin:0}
body{width:1000px;font-family:Geist;color:#e6f1f3;background:transparent;-webkit-font-smoothing:antialiased}
.board{position:relative;overflow:hidden;border-radius:20px;border:1px solid #17303a;padding:44px;
  background:radial-gradient(700px 420px at 88%% -5%%,#12505a99,transparent 70%%),radial-gradient(620px 420px at 0%% 110%%,#0c3a4a99,transparent 70%%),#080d13}
img{display:block}
.shot{border-radius:12px;box-shadow:0 24px 60px #000b,0 2px 8px #0008}
.dim{color:#93a9b1;font-weight:450}
.cap{font-size:17px;font-weight:650;margin-bottom:4px}
.sub{font-size:14.5px;color:#93a9b1;margin-bottom:18px;line-height:1.4}
.hero{display:grid;grid-template-columns:1fr 430px;gap:48px;align-items:center;padding:48px 52px}
.hero .logo{width:216px;margin:0 0 26px -6px}
.hero h1{font-size:42px;font-weight:750;line-height:1.12;letter-spacing:-.03em}
.hero p{font-size:20px;line-height:1.42;color:#b4c7cd;margin:16px 0 24px;text-wrap:balance}
.tags{display:flex;flex-wrap:wrap;gap:8px}
.tags b{font-size:14.5px;font-weight:550;color:#c8e9ec;border:1px solid #24505b;background:#0f2a33;border-radius:99px;padding:6px 13px}
""" % data_url(UI / "fonts" / "geist-latin-wght-normal.woff2", "font/woff2")


def main():
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(UI)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}/"
    emblem = data_url(HERE.parent / "src-tauri" / "icons" / "emblem.webp", "image/webp")
    with sync_playwright() as p:
        browser = p.chromium.launch(channel="msedge")

        def page(file, width, height, change="{}"):
            g = browser.new_page(viewport={"width": width, "height": height}, device_scale_factor=2)
            g.add_init_script(STUB + DATA + f"Object.assign(data, {change});")
            g.goto(url + file)
            g.wait_for_selector("#card:not([hidden]), .card")
            g.evaluate("document.fonts.ready")
            return g

        def take(g, what="#card"):
            g.mouse.move(470, 850)
            g.wait_for_timeout(300)
            png = base64.b64encode(g.locator(what).screenshot(omit_background=True)).decode()
            g.close()
            return f"data:image/png;base64,{png}"

        def widget(change="{}", *clicks):
            g = page("index.html", 480, 860, change)
            for c in clicks:
                g.locator(c).first.click()
                g.wait_for_timeout(80)
            return take(g)

        def board(name, body, extra="", width=1000, height=800, what=".board"):
            g = browser.new_page(viewport={"width": width, "height": height}, device_scale_factor=2 if what == ".board" else 1)
            g.set_content(f"<style>{STYLE}{extra}</style>{body}")
            g.evaluate("document.fonts.ready")
            g.wait_for_timeout(200)
            g.locator(what).screenshot(path=str(HERE / name), omit_background=True)
            g.close()

        shot = lambda image, width: f'<img class="shot" src="{image}" style="width:{width}px">'
        node = ("[data-sort=cpu]", '[data-open="node"]')

        # The top of the page. The emblem already spells the name, so nothing here repeats it.
        front = widget("{emblem: false}", *node)
        hero = f"""<div class="board hero"><div><img class="logo" src="{emblem}"><h1>See what’s using your PC</h1>
            <p>Close what you don’t need. What Windows needs stays out of reach.</p>
            <div class="tags"><b>CPU</b><b>Memory</b><b>GPU</b><b>Every PID</b></div></div>{shot(front, 430)}</div>"""
        board("hero.png", hero)
        # GitHub shows this one when somebody shares a link to the project. It's added by hand in the repository's settings.
        board("social.png", hero, "body{width:1280px}.board{height:640px;border:0;border-radius:0;padding:0 80px;grid-template-columns:1fr 410px;gap:64px}.hero h1{font-size:52px}.hero .shot{width:410px!important}", 1280, 640, "body")

        # Closing something
        opened = widget("{emblem: false, view: 'glance'}", *node)
        asking = widget("{emblem: false, view: 'glance'}", *node, ".p[data-id] .c >> nth=1")
        board("closing.png", f"""<div class="board two"><div><div class="cap">Open a program</div><div class="sub">See its PIDs and what each one uses.</div>{shot(opened, 430)}</div>
            <div><div class="cap">Hold to close</div><div class="sub">A click by accident does nothing.</div>{shot(asking, 430)}</div></div>""",
            ".two{display:grid;grid-template-columns:auto auto;justify-content:space-evenly;padding:38px 30px 46px}")

        # Views
        small = widget("{view: 'glance'}")
        full = widget()
        board("views.png", f"""<div class="board two"><div><div class="cap">Standard</div><div class="sub">With the busiest program under each figure.</div>{shot(full, 430)}</div>
            <div><div class="cap">Glance</div><div class="sub">Everything on one line.</div>{shot(small, 358)}
            <div class="cap" style="margin-top:26px">Faded</div><div class="sub">While your mouse is somewhere else.</div><div style="opacity:.4">{shot(small, 358)}</div></div></div>""",
            ".two{display:grid;grid-template-columns:auto auto;justify-content:space-evenly;padding:38px 30px 46px}")

        # Themes, in dark and light
        some = [("Voltage", "dark"), ("Violet Hour", "dark"), ("Clean Slate", "light"), ("Molten", "dark"), ("Abyss", "dark"), ("Deep Navy", "light")]
        cells = "".join(f'<div><div class="cap">{t} <span class="dim">{m}</span></div><img class="shot" src="{widget(f"{{emblem: false, busiest: false, theme: {t!r}, mode: {m!r}}}")}"></div>' for t, m in some)
        board("themes.png", f'<div class="board three">{cells}</div>', ".three{display:grid;grid-template-columns:repeat(3,1fr);gap:30px 22px;padding:34px 30px 40px}.three .shot{width:100%}.three .cap{margin-bottom:12px;font-size:16px}")

        # Settings
        g = page("settings.html", 940, 652)
        g.click("nav button:text-is('Widget')")
        settings = take(g, "body")
        board("settings.png", f'<div class="board" style="padding:34px"><img class="shot" style="width:100%;border:1px solid #26343d" src="{settings}"></div>')
        print("Saved in", HERE, flush=True)
        # Edge can take over a minute to shut down on a busy PC. Playwright's own process sees to it after this one ends.
        os._exit(0)


if __name__ == "__main__":
    main()

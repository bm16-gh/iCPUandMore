"""Remakes the pictures in the README from the app's own pages, with made-up figures.

python docs/make_pictures.py        Needs: pip install -r tests/requirements.txt, and Microsoft Edge
"""
import base64
import functools
import http.server
import sys
import threading
from pathlib import Path

from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "tests"))
from ui_check import STUB, UI, Quiet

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
    theme: "Clean Slate", mode: "dark",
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
    ? { theme: "Clean Slate", mode: "dark", on_top: true, size: 100, opacity: 100, yellow: 75, red: 90, start_with_windows: false, version: "0.1.0", slow: [] }
    : invoke(name, args);
}
"""


def main():
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(UI)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}/"
    with sync_playwright() as p:
        browser = p.chromium.launch(channel="msedge")

        def page(file, width, height):
            g = browser.new_page(viewport={"width": width, "height": height}, device_scale_factor=2)
            g.add_init_script(STUB + DATA)
            g.goto(url + file)
            g.wait_for_selector("#card:not([hidden]), .card")
            g.evaluate("document.fonts.ready")
            return g

        def take(g, what="#card"):
            return base64.b64encode(g.locator(what).screenshot(omit_background=True)).decode()

        closed = take(page("index.html", 480, 860))
        g = page("index.html", 480, 860)
        g.click("[data-sort=cpu]")
        g.click('[data-open="node"]')
        g.locator('.p[data-id] .c').nth(1).click()
        g.wait_for_timeout(600)
        g.mouse.move(470, 850)
        opened = take(g)
        settings = take(page("settings.html", 900, 700), "body")

        def picture(name, width, body):
            g = browser.new_page(viewport={"width": width, "height": 100}, device_scale_factor=2)
            g.set_content("<style>body{margin:0;padding:44px;display:flex;flex-wrap:wrap;gap:36px;align-items:flex-start;justify-content:center;"
                          "background:radial-gradient(90% 80% at 10% 0,#2c7784,transparent),radial-gradient(80% 90% at 100% 100%,#0d3f55,transparent),#143541}"
                          "img{display:block;filter:drop-shadow(0 14px 26px #0008)}</style>" + body)
            g.wait_for_timeout(200)
            g.locator("body").screenshot(path=str(HERE / name))

        image = lambda data, width: f'<img src="data:image/png;base64,{data}" width="{width}">'
        picture("widget.png", 1024, image(closed, 450) + image(opened, 450))
        picture("settings.png", 960, image(settings, 820).replace("<img", '<img style="border-radius:10px"'))
        # GitHub shows this one when somebody shares a link to the project. It's added by hand in the repository's settings.
        emblem = base64.b64encode((HERE.parent / "src-tauri" / "icons" / "emblem.webp").read_bytes()).decode()
        g = browser.new_page(viewport={"width": 1280, "height": 640})
        g.set_content("<style>body{margin:0;height:640px;display:flex;gap:56px;align-items:center;justify-content:center;background:radial-gradient(90% 80% at 10% 0,#2c7784,transparent),#0b1d24}"
                      "img{display:block;filter:drop-shadow(0 14px 26px #0008)}</style>"
                      f'<img src="data:image/webp;base64,{emblem}" width="500">' + image(closed, 560))
        g.wait_for_timeout(200)
        g.screenshot(path=str(HERE / "social.png"))
        browser.close()


if __name__ == "__main__":
    main()

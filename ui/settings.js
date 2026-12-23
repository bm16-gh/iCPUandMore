// The settings window. Every change is saved as it's made. Names come from other programs, so they only go in as text.
import { THEMES, isDark, systemDark, themeStyle } from "./themes.js";
import { el, put } from "./widget.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const nav = document.querySelector("nav");
const main = document.querySelector("main");
const error = el("div", "", { id: "error", role: "alert" });
let problem = ""; // why the last change was refused

let s; // the settings, the version and the slow moments
let tab = "Themes";
let checks = []; // bring each control on this page up to date

async function ask(what, args) {
  try {
    const r = await invoke(what, args);
    problem = "";
    draw();
    return r;
  } catch (e) {
    problem = String(e?.message ?? e);
    // The control already moved, so put it back.
    draw();
  }
}

// A slider sends many changes. Only the latest one waits while another is being made.
let busy = false;
let next = null;
async function change(c) {
  next = { ...next, ...c };
  if (busy) return;
  busy = true;
  while (next) {
    const now = next;
    next = null;
    await ask("change", { change: now });
  }
  busy = false;
}

// ---------- controls ----------

const row = (label, control, more) => el("div", "row", {}, el("div", "", {}, label, ...(more ? [el("span", "d", {}, more)] : [])), control);

function toggle(label, name, more) {
  const b = el("button", "switch", { type: "button", role: "switch", ariaLabel: label, onclick: () => change({ [name]: !s[name] }) });
  checks.push(() => (b.ariaChecked = String(s[name])));
  return row(label, b, more);
}

function choice(label, name, options, more) {
  const box = el("div", "seg", { role: "group", ariaLabel: label });
  for (const [value, text] of options) {
    const b = el("button", "", { type: "button", onclick: () => change({ [name]: value }) }, text);
    checks.push(() => (b.ariaPressed = String(s[name] === value)));
    box.append(b);
  }
  return row(label, box, more);
}

function slider(label, name, min, max, step, more, tint = "--ac") {
  const out = el("output");
  const i = el("input", "", { type: "range", min, max, step, ariaLabel: label });
  i.style.setProperty("--tint", `var(${tint})`);
  const show = () => {
    put(out, `${i.value}%`);
    i.style.setProperty("--at", `${((i.value - min) / (max - min)) * 100}%`);
  };
  i.oninput = () => (show(), change({ [name]: Number(i.value) }));
  // Not under the user's hand.
  let held = false;
  i.onpointerdown = () => (held = true);
  i.onpointerup = i.onpointercancel = i.onlostpointercapture = () => ((held = false), draw());
  checks.push(() => held || ((i.value = s[name]), show()));
  return row(label, el("div", "slide", {}, i, out), more);
}

/** A button that has to be clicked twice. */
function twice(text, sure, act) {
  const b = el("button", "btn", { type: "button" }, text);
  let timer;
  const calm = () => (clearTimeout(timer), (timer = 0), b.classList.remove("sure"), put(b, text));
  b.onclick = async () => {
    if (!timer) {
      b.classList.add("sure");
      put(b, sure);
      timer = setTimeout(calm, 5000);
      return;
    }
    calm();
    await act();
  };
  return b;
}

// ---------- pages ----------

const LABELS = { cpu: "CPU", memory: "Memory", gpu: "GPU", "input and output": "Input and output", "page faults": "Page faults" };

const pages = {
  Themes: () => [
    choice("Dark or light", "mode", [["system", "Same as Windows"], ["dark", "Dark"], ["light", "Light"]]),
    el("div", "cards", {}, ...THEMES.map(([name]) => {
      const mini = el("span", "mini", {}, ...[["CPU", 38], ["Memory", 78], ["GPU", 93]].flatMap(([label, n], level) => {
        const i = el("i");
        i.style.width = `${n}%`;
        return [el("span", "", {}, label), el("span", `l${level}`, {}, el("span", "bar", {}, i)), el("span", `l${level}`, {}, el("b", "n", {}, `${n}%`))];
      }));
      const b = el("button", "card", { type: "button", onclick: () => change({ theme: name }) }, mini, name);
      checks.push(() => {
        mini.style.cssText = themeStyle(name, isDark(s.mode));
        b.ariaPressed = String(s.theme === name);
      });
      return b;
    })),
  ],
  Widget: () => [
    el("h2", "", {}, "Look"),
    slider("Size", "size", 75, 150, 5),
    slider("Opacity", "opacity", 40, 100, 5),
    el("h2", "", {}, "Warning levels"),
    slider("Turn yellow at", "yellow", 30, 98, 1, "For CPU, memory and GPU", "--wn"),
    slider("Turn red at", "red", 31, 99, 1, "Always above yellow", "--bad"),
    el("h2", "", {}, "Window"),
    toggle("Keep in front", "on_top", "Stays above your other windows"),
    toggle("Start with Windows", "start_with_windows"),
    el("h2", "", {}, "Start over"),
    row("Restore defaults", twice("Restore…", "Yes, restore", () => ask("reset")), "Puts every setting back. The widget stays where it is, and slow moments are kept."),
  ],
  "Slow moments": () => {
    const list = el("div");
    let drawn;
    const clear = twice("Clear all…", "Yes, clear all", async () => {
      await ask("clear_slow");
      await refresh();
    });
    checks.push(() => {
      const text = JSON.stringify(s.slow);
      if (text === drawn) return;
      drawn = text;
      clear.disabled = !s.slow.length;
      // A new one arriving mustn't close what's being read.
      const open = new Set([...list.querySelectorAll("[open]")].map((d) => d.dataset.at));
      list.replaceChildren(
        ...s.slow.map((m) =>
          el("details", "old", { open: open.has(m.at + m.why), data: { at: m.at + m.why } }, el("summary", "", {}, el("time", "", {}, m.at), el("span", "", {}, m.why)),
            el("dl", "", {}, ...Object.keys(LABELS).filter((k) => m.busiest[k]?.length).flatMap((k) => [el("dt", "", {}, LABELS[k]), el("dd", "", {}, m.busiest[k].join(", "))])))),
      );
      if (!s.slow.length) list.append(el("p", "d", {}, "None yet."));
    });
    return [
      el("div", "top", {}, el("p", "d", {}, "When the PC slowed down, and what was busiest at the time. It notes CPU over 90% for 10 seconds, committed memory passing 90%, windows that stop responding, and the widget itself being held up. The newest 200 are kept."), clear),
      list,
    ];
  },
  About: () => {
    const fact = (label, text) => row(label, "", text);
    return [
      el("img", "emblem", { src: "emblem.webp", alt: "iCPU and More", draggable: false }),
      el("p", "", {}, "A small widget that shows what is using your CPU, memory and GPU, and closes programs that are safe to close."),
      el("h2", "", {}, "What the figures mean"),
      fact("CPU", "A share of the whole PC, so all programs together reach 100%."),
      fact("Memory", "What a program holds that no other program shares, the same as Task Manager’s main list."),
      fact("GPU", "The busiest part of the graphics card. Blank means a program isn’t using it."),
      fact("System Essentials", "Everything Windows needs to keep running. It can’t be closed from here."),
      fact("Needs admin", "Services and programs that Windows won’t let an ordinary program close."),
      el("h2", "", {}, "Your privacy"),
      fact("This app sends nothing", "It never connects to the internet itself, and has no accounts or tracking. Slow moments save program names and figures only. Its windows are drawn by Microsoft Edge WebView2, a part of Windows that has its own privacy settings."),
      el("h2", "", {}, "This version"),
      fact("Version", s.version),
      fact("License", "MIT. The font is Geist, under the SIL Open Font License. Licenses for the libraries inside are in the app’s folder."),
    ];
  },
};

// ---------- drawing ----------

function draw() {
  document.documentElement.style.cssText = themeStyle(s.theme, isDark(s.mode));
  for (const c of checks) c();
  put(error, problem || (s.save_failed ? "Your settings couldn’t be saved. The disk may be full, or another program may be using the file. The app keeps trying." : ""));
}

function go(to) {
  tab = to;
  checks = [];
  problem = "";
  for (const b of nav.querySelectorAll("button")) b.ariaCurrent = b.textContent === tab ? "page" : null;
  main.replaceChildren(el("h1", "", {}, tab), ...pages[tab](), error);
  main.scrollTop = 0;
  draw();
}

function take(now) {
  s = now;
  draw();
}

async function refresh() {
  const now = await ask("settings");
  if (now) take(now);
}

s = await invoke("settings");
for (const t of Object.keys(pages)) nav.append(el("button", "", { type: "button", onclick: () => (go(t), refresh()) }, t));
nav.append(el("span", "d", {}, `Version ${s.version}`));
go(tab);
systemDark.addEventListener("change", draw);
// Startup can be changed in Task Manager, and slow moments happen while this is open.
addEventListener("focus", refresh);
document.addEventListener("contextmenu", (e) => e.preventDefault());
await listen("settings", (e) => take(e.payload));
await document.fonts.ready;
invoke("ready");

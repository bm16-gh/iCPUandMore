// Talks to the app, keeps the page's state, and guards closing against accidents.
import { isDark, systemDark, themeStyle } from "./themes.js";
import { ADMIN, adminRow, arrange, askBox, fill, groupRow, index, moments, place, programList, put, reveal } from "./widget.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const card = $("card");
const meters = [...card.querySelectorAll(".m")];

const IGNORE = 400; // ms after the question appears before the hold counts
const HOLD = 1000;
const GIVE_UP = 10000;

let view = null;
let now = null; // the same figures, by name and by id
let sort = null; // cpu, memory or gpu while the list is open
const open = new Set(); // names of open programs
let shown = null; // the order rows are drawn in
let over = false; // the mouse is over the list
let ask = null; // the question on screen
const jobs = new Map(); // what is closing, or wouldn't, by the row it's about
let jobNumber = 0;
let said = "";
let saidTimer;

const box = askBox();
const list = programList($("list"), box);
const adminHead = groupRow(ADMIN, "g", true);
const essentials = groupRow("System Essentials", "g", false);
let adminRows = new Map();
$("fixed").append(adminHead);
$("essentials").append(essentials);

/** Ask the app to do something whose failure the user can't act on. */
async function tell(what, args) {
  try {
    return await invoke(what, args);
  } catch (e) {
    console.warn(what, e);
  }
}

// ---------- drawing ----------

let styled = "";
function theme() {
  const css = themeStyle(view.theme, isDark(view.mode));
  if (css !== styled) document.documentElement.style.cssText = styled = css;
}

/** What the widget shows, and in which order. */
function arrangeFace() {
  card.classList.toggle("glance", view.view === "glance");
  card.classList.toggle("quiet", !view.busiest);
  card.querySelector(".face img").hidden = !view.emblem;
  const sorted = view.order.map((k) => meters.find((m) => m.dataset.sort === k));
  if (sorted.some((m, i) => m.parentNode.children[i] !== m)) sorted[0].parentNode.append(...sorted);
  for (const m of meters) m.hidden = view.off.includes(m.dataset.sort);
}

// ---------- how solid it is ----------

let inside = false; // the mouse is on the widget
let idle = false; // and hasn't been for a while
let through = true; // with click thru on, until the app says Ctrl is held
let idleTimer;

function dim() {
  let solid = view.opacity;
  if (view.click_through && through) solid = Math.min(solid, view.click_opacity);
  if (view.fade && idle) solid = Math.min(solid, view.fade_opacity);
  // A question about closing something has to be easy to read.
  card.style.opacity = (ask ? 100 : solid) / 100;
}

/** Someone is using it, or just was. Start counting again. */
function stir() {
  clearTimeout(idleTimer);
  idle = false;
  if (!view) return;
  dim();
  if (!inside && view.fade) idleTimer = setTimeout(() => (ask ? stir() : ((idle = true), dim())), view.fade_after * 1000);
}

function enter(now) {
  if (inside === now) return;
  inside = now;
  tell("hover", { over: now });
  stir();
}

let sent = "";
function fit() {
  const [width, height] = [card.offsetWidth, card.offsetHeight];
  if (!width || sent === `${width}x${height}`) return;
  sent = `${width}x${height}`;
  tell("fit", { width, height });
}

/** `asked` means the user changed what's shown, so rows may move even under the mouse. */
function draw(asked = false) {
  if (!view) return;
  card.hidden = false;
  arrangeFace();
  dim();
  for (const m of meters) {
    const k = m.dataset.sort;
    const v = view.totals[k];
    const level = view.totals[`${k}_level`];
    m.className = level ? `m l${level}` : "m";
    m.setAttribute("aria-expanded", sort === k);
    m.querySelector("i").style.width = `${Math.min(100, Math.max(0, v ?? 0))}%`;
    put(m.querySelector(".n"), v == null ? "" : `${Math.round(v)}%`);
    put(m.querySelector("small"), view.under[k] ?? "");
  }
  $("open").hidden = !sort;
  if (sort) drawOpen(asked);
  fit();
}

function drawOpen(asked) {
  // The first draw after opening has no programs yet, so there's nothing to keep still.
  const still = shown?.programs.length && !asked && (over || ask);
  if (!still) {
    shown = arrange(view, sort, open, shown);
    forget();
  } else if (!ask) fill(shown, view, sort, open);

  for (const c of $("head").querySelectorAll("[data-col]")) c.classList.toggle("on", c.dataset.col === sort);
  const loose = list.draw({ shown, now, open, ask, jobs, locked: view.elevated });

  adminHead.update(view.admin, open.has(ADMIN));
  const rows = new Map((shown.admin ?? []).map((k) => [k, adminRows.get(k) ?? adminRow(now.admin.get(k))]));
  if (view.admin.items) for (const [k, row] of rows) row.update(now.admin.get(k) ?? null);
  place($("admin"), [...rows.values()]);
  $("admin").hidden = !rows.size;
  adminRows = rows;
  essentials.update(view.essentials);

  put($("say"), loose[0]?.text || said || `Other ${view.other_cpu.toFixed(1)}%: processes that already ended, and Windows itself`);
  drawSlow();
}

let slowDrawn = "";
function drawSlow() {
  const text = JSON.stringify(shown.slow);
  if (text === slowDrawn) return;
  slowDrawn = text;
  $("slow").hidden = !shown.slow.length;
  put($("slow-count"), String(shown.slow.length));
  moments($("moments"), shown.slow);
}

/** Drop open programs and messages whose program has ended. */
function forget() {
  if (!view.programs.length) return;
  for (const name of open) if (name !== ADMIN && !now.programs.has(name)) open.delete(name);
  for (const [k, job] of jobs) {
    const p = now.programs.get(job.name);
    const gone = !p || (p.folders && (job.id ? !now.ids.has(job.id) : !p.folders.some((f) => f.folder === job.folder)));
    if (job.stuck && gone) jobs.delete(k);
  }
  showing();
}

function take(v) {
  const was = view;
  view = v;
  now = index(v);
  theme();
  const differs = (...names) => was && names.some((n) => was[n] !== v[n]);
  // Changing how faint it gets shows it straight away.
  if (v.fade && !inside && differs("fade", "fade_opacity")) idle = true;
  else if (!was || differs("opacity", "fade", "fade_after", "click_through", "click_opacity")) stir();
  if (v.elevated && ask) drop();
  else draw();
}

/** Tell the app which PIDs to send, then fetch them rather than wait for the next reading. */
let told = "";
async function showing() {
  const args = { list: !!sort, open: sort ? [...open].sort() : [] };
  const text = JSON.stringify(args);
  if (text === told) return;
  told = text;
  await tell("showing", args);
  if (!sort || told !== text) return;
  const v = await tell("view");
  if (v && told === text) take(v);
}

/** Open the list sorted by one figure, or close it. */
function sortBy(k) {
  sort = k;
  if (!sort) {
    shown = null;
    over = false;
  }
  draw(true);
  showing();
}

function say(text) {
  said = text;
  clearTimeout(saidTimer);
  if (text) saidTimer = setTimeout(() => ((said = ""), draw()), GIVE_UP);
}

// ---------- the question ----------

async function question(target, force) {
  const mine = (ask = { ...target, force, title: "\u00a0", warnings: [], ready: 0 });
  say("");
  box.show(ask);
  draw();
  reveal($("list"), box);
  box.no.focus({ preventScroll: true });
  mine.timer = setTimeout(expire, GIVE_UP);
  let q;
  try {
    q = await invoke("question", { name: target.name, folder: target.folder, id: target.id, force });
  } catch (e) {
    if (ask === mine) {
      say(String(e?.message ?? e));
      drop();
    }
    return;
  }
  // Cancelled before the answer came, so the app has to be told again.
  if (ask !== mine) return ask ? undefined : tell("cancel");
  Object.assign(mine, q, { ready: performance.now() });
  clearTimeout(mine.timer);
  mine.timer = setTimeout(expire, GIVE_UP);
  box.show(mine);
  reveal($("list"), box);
  fit();
}

function expire() {
  if (hold) ask.late = true; // decided when the hold ends
  else drop();
}

/** Every way out of the question except a full hold. */
function drop() {
  if (!ask) return;
  const { key, timer } = ask;
  const focused = box.contains(document.activeElement);
  ask = null;
  clearTimeout(timer);
  stop();
  tell("cancel");
  draw();
  if (focused) refocus(key);
}

function refocus(key) {
  const b = [...$("list").querySelectorAll("button")].find((b) => b.target?.key === key || (b.job?.key === key && b.dataset.job === "force"));
  b?.focus({ preventScroll: true });
}

async function complete() {
  const { key, name, folder, id, token, timer } = ask;
  ask = null;
  clearTimeout(timer);
  stop();
  const job = { key, name, folder, id, text: "Closing…", stuck: false, number: ++jobNumber };
  jobs.set(key, job);
  draw();
  try {
    const r = await invoke("close_it", { token });
    job.text = r.message;
    job.stuck = r.still_open;
  } catch (e) {
    job.text = String(e?.message ?? e);
  }
  if (!job.stuck) {
    if (jobs.get(key) === job) jobs.delete(key);
    say(job.text);
  }
  draw();
}

// ---------- the hold ----------

let hold = null;

function stop() {
  if (!hold) return;
  const { timer, pointer } = hold;
  hold = null;
  clearInterval(timer);
  box.hold.classList.remove("go");
  if (box.hold.hasPointerCapture(pointer)) box.hold.releasePointerCapture(pointer);
  if (ask?.late) drop();
}

const onHold = (x, y) => {
  const r = box.hold.getBoundingClientRect();
  return x >= r.left && x < r.right && y >= r.top && y < r.bottom;
};

box.hold.addEventListener("pointerdown", (e) => {
  if (hold || !ask?.ready || e.button !== 0 || !e.isPrimary || performance.now() - ask.ready < IGNORE) return;
  box.hold.setPointerCapture(e.pointerId);
  box.hold.classList.add("go");
  hold = { pointer: e.pointerId, held: 0, last: performance.now(), x: e.clientX, y: e.clientY };
  hold.timer = setInterval(() => {
    // If the PC stalls, a release may be waiting its turn. So one long gap counts for little.
    const t = performance.now();
    hold.held += Math.min(100, t - hold.last);
    hold.last = t;
    if (hold.held < HOLD) return;
    if (onHold(hold.x, hold.y)) complete();
    else stop();
  }, 50);
});
box.hold.addEventListener("pointermove", (e) => {
  if (!hold) return;
  hold.x = e.clientX;
  hold.y = e.clientY;
  if (!(e.buttons & 1) || !onHold(e.clientX, e.clientY)) stop();
});
for (const n of ["pointerup", "pointercancel", "lostpointercapture"]) box.hold.addEventListener(n, stop);
$("list").addEventListener("scroll", stop);

// ---------- mouse and keyboard ----------

let pressedInBox = false;
document.addEventListener("pointerdown", (e) => (pressedInBox = box.contains(e.target)), true);

document.addEventListener("click", (e) => {
  // Letting go after a drag isn't a click.
  if (dragged) return (dragged = false);
  if (ask) {
    // A click anywhere else only cancels. One that began on the hold button and slid off isn't a click elsewhere.
    if (e.target.closest(".no") || (!box.contains(e.target) && (e.detail === 0 || !pressedInBox))) drop();
    return;
  }
  const b = e.target.closest("button");
  if (!b) return;
  if (b.dataset.sort) {
    sortBy(sort === b.dataset.sort ? null : b.dataset.sort);
  } else if (b.dataset.open) {
    const name = b.dataset.open;
    if (!open.delete(name) && !b.classList.contains("gone")) open.add(name);
    draw();
    showing();
  } else if (b.target) question(b.target, false);
  else if (b.dataset.job === "force") question(b.job, true);
  else if (b.dataset.job === "ok") {
    jobs.delete(b.job.key);
    draw();
  } else if (b.classList.contains("slow")) {
    const was = b.getAttribute("aria-expanded") === "true";
    b.setAttribute("aria-expanded", !was);
    $("moments").hidden = was;
    fit();
  }
});

// Rows stay put while the mouse is over them, and catch up when it leaves.
$("open").addEventListener("pointerenter", () => (over = true));
$("open").addEventListener("pointerleave", () => {
  over = false;
  draw();
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") drop();
});
addEventListener("blur", drop);
document.documentElement.addEventListener("mouseenter", () => enter(true));
document.documentElement.addEventListener("mouseleave", () => enter(false));
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) return stir();
  over = false;
  drop();
});

// The card's background, the column headings and the three figures drag the widget. Nothing near a close button does.
let press = null;
let dragged = false;
document.addEventListener("mousedown", (e) => {
  const loose = e.target.closest("#card") && (!e.target.closest("button, #open") || e.target.closest(".m"));
  dragged = false;
  press = e.button === 0 && (loose || e.target.closest("#head, #say")) ? e : null;
});
document.addEventListener("mouseup", () => (press = null));
document.addEventListener("mousemove", (e) => {
  if (!press) return;
  if (e.buttons !== 1) return (press = null);
  if (Math.hypot(e.screenX - press.screenX, e.screenY - press.screenY) < 4) return;
  press = null;
  dragged = true;
  drop();
  tell("drag");
});
document.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  drop();
  tell("menu");
});

// ---------- start ----------

systemDark.addEventListener("change", () => view && theme());
new ResizeObserver(fit).observe(card);
await listen("view", (e) => take(e.payload));
await listen("through", (e) => {
  through = e.payload;
  if (through) {
    // It can't tell that the mouse has left.
    over = false;
    enter(false);
  }
  draw();
});
await listen("list", (e) => {
  if (e.payload === !!sort) return;
  drop();
  sortBy(e.payload ? view.order.find((k) => !view.off.includes(k)) : null);
  stir();
});
showing();
const first = await tell("view");
if (first && !view) take(first);

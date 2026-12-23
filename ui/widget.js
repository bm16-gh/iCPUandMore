// Draws the rows. Names and paths come from other programs, so text only ever goes in as text, never as HTML.

export const ADMIN = "Needs admin";

const pc = (v) => (v < 0.05 ? "0%" : `${v.toFixed(1)}%`);
const gpu = (v) => (v == null || v < 0.05 ? "" : pc(v));
export function size(bytes) {
  const gb = bytes / 2 ** 30;
  return gb < 0.1 ? `${Math.max(1, Math.round(gb * 1024))} MB` : `${gb.toFixed(1)} GB`;
}
const pids = (n) => `${n} PID${n === 1 ? "" : "s"}`;

/** One key for each thing a row can stand for. NUL can't be in a Windows name or path. */
export const key = (kind, name, folder = "", id = "") => [kind, name, folder, id].join("\0");

/** Make an element. `props` are properties, except data, which becomes data-* attributes. */
export function el(tag, className, props = {}, ...kids) {
  const n = document.createElement(tag);
  if (className) n.className = className;
  const { data, ...rest } = props;
  Object.assign(n, rest);
  Object.assign(n.dataset, data);
  n.append(...kids);
  return n;
}
export const put = (n, text) => n.textContent !== text && (n.textContent = text);
const tip = (n, text) => n.title !== text && (n.title = text);
const button = (className, text, data) => el("button", className, { type: "button", data }, text);

// ---------- what goes where ----------

const total = (ids, by) => ids.reduce((t, x) => t + (x[by] ?? 0), 0);
const most = (by, name) => (a, b) => (b[by] ?? 0) - (a[by] ?? 0) || (a[name] < b[name] ? -1 : a[name] > b[name] ? 1 : 0);

const folders = (p, by) =>
  [...p.folders]
    .sort((a, b) => total(b.ids, by) - total(a.ids, by) || (a.folder < b.folder ? -1 : 1))
    .map((f) => ({ folder: f.folder, label: f.label, ids: [...f.ids].sort(most(by, "pid")).map((x) => ({ id: x.id, pid: x.pid })) }));

const adminKey = (x) => `${x.pid}\0${x.name}`;
const admins = (view, by) => view.admin.items && [...view.admin.items].sort(most(by, "name")).map(adminKey);

/** The order to draw things in. It's kept as it is while the mouse is over the list. */
export function arrange(view, by, open, old) {
  const had = new Map(old?.programs.map((p) => [p.name, p.folders]));
  return {
    programs: [...view.programs].sort(most(by, "name")).map((p) => ({
      name: p.name,
      folders: !open.has(p.name) ? null : p.folders ? folders(p, by) : (had.get(p.name) ?? null),
    })),
    admin: open.has(ADMIN) ? (admins(view, by) ?? old?.admin ?? null) : null,
    slow: view.slow,
  };
}

/** Add only the PIDs the user just asked to see. */
export function fill(shown, view, by, open) {
  for (const s of shown.programs) {
    if (!open.has(s.name)) s.folders = null;
    else if (!s.folders) {
      const p = view.programs.find((p) => p.name === s.name);
      if (p?.folders) s.folders = folders(p, by);
    }
  }
  if (!open.has(ADMIN)) shown.admin = null;
  else shown.admin ??= admins(view, by);
}

/** The latest figures, by name and by id. */
export const index = (view) => ({
  programs: new Map(view.programs.map((p) => [p.name, p])),
  ids: new Map(view.programs.flatMap((p) => (p.folders ?? []).flatMap((f) => f.ids.map((x) => [x.id, x])))),
  admin: new Map((view.admin.items ?? []).map((x) => [adminKey(x), x])),
});

// ---------- rows ----------

function figures(row, x) {
  const [cpu, memory, g] = row.cells;
  put(cpu, pc(x.cpu));
  put(memory, size(x.memory));
  put(g, gpu(x.gpu));
}

function line(tag, className, first, last) {
  const cells = [el("span"), el("span"), el("span")];
  const row = el(tag, `r ${className}`, tag === "button" ? { type: "button" } : {}, el("span", "", {}, ...first), ...cells, last ?? el("span"));
  row.cells = cells;
  return row;
}

/** A program, Needs admin, or System Essentials. Only the first two can be opened. */
export function groupRow(name, className, opens) {
  const count = el("span", "d");
  const row = line(opens ? "button" : "div", className, [el("span", "a", {}, opens ? "›" : ""), el("b", "", { title: name }, name), count]);
  if (opens) row.dataset.open = name;
  row.update = (x, open) => {
    if (opens) row.setAttribute("aria-expanded", open);
    row.classList.toggle("gone", !x);
    if (!x) return;
    figures(row, x);
    // The count makes way, because both don't fit.
    put(count, x.frozen ? "Not responding" : pids(x.count));
    count.className = x.frozen ? "bad" : "d";
  };
  return row;
}

function pidRow(target, pid) {
  const extra = el("span", "d cut");
  const close = button("c", "Close…");
  close.setAttribute("aria-label", `Close ${target.name}, PID ${pid}…`);
  close.target = target;
  const row = line("div", "p", [el("span", "", {}, String(pid)), extra], close);
  row.dataset.id = target.id;
  // x is undefined when nothing is known yet, and null when it has ended.
  row.update = (x, locked) => {
    close.hidden = locked;
    if (x === undefined) return;
    row.classList.toggle("gone", !x);
    close.disabled = !x;
    if (!x) return;
    figures(row, x);
    put(extra, x.frozen ? "Not responding" : `${size(x.committed)} committed`);
    extra.className = x.frozen ? "bad cut" : "d cut";
  };
  return row;
}

function allButton(target) {
  const b = button("all", "");
  b.target = target;
  b.update = (count, locked) => {
    b.hidden = locked;
    b.style.visibility = count > 1 ? "" : "hidden";
    if (count > 1) put(b, `Close all ${count}…`);
  };
  return b;
}

function folderRow(f, all) {
  const path = el("span", "d cut", {}, f.folder);
  const row = el("div", "folder", {}, el("span", "", { title: f.folder }, el("span", "label cut", {}, f.label), path), all);
  row.update = all.update;
  return row;
}

function allRow(all) {
  const row = el("div", "allb", {}, all);
  row.update = all.update;
  return row;
}

export function adminRow(x) {
  const note = el("span", "note d");
  const row = line("div", "p", [el("span", "cut", { title: x.name }, x.name), el("span", "d", {}, x.pid ? String(x.pid) : "")]);
  row.append(note);
  row.update = (x) => {
    row.classList.toggle("gone", !x);
    if (!x) return;
    figures(row, x);
    put(note, x.note ?? "");
    note.hidden = !x.note;
  };
  return row;
}

/** Stands where a row was while it closes, and afterwards if it wouldn't. */
function jobRow(job) {
  const text = el("span");
  const ok = button("all", "OK", { job: "ok" });
  const force = button("all", "Force close…", { job: "force" });
  const row = el("div", "job", {}, text, ok, force);
  ok.job = force.job = job;
  row.update = () => {
    put(text, job.text);
    ok.hidden = force.hidden = !job.stuck;
  };
  return row;
}

/** The question. There's one, moved to wherever it was asked. */
export function askBox() {
  const title = el("p", "", { id: "ask-title" });
  const warnings = el("ul", "", { id: "ask-warnings" });
  const label = el("span");
  const hold = el("button", "hold", { type: "button" }, el("i"), label);
  const no = button("no", "Cancel");
  const box = el("div", "ask", {}, title, warnings, hold, el("span", "d", {}, "Unsaved work is lost."), no);
  box.setAttribute("role", "alertdialog");
  box.setAttribute("aria-labelledby", "ask-title");
  box.setAttribute("aria-describedby", "ask-warnings");
  box.show = (ask) => {
    put(title, ask.title);
    warnings.replaceChildren(...ask.warnings.map((w) => el("li", "", {}, w)));
    warnings.hidden = !ask.warnings.length;
    put(label, ask.force ? "Hold to force close" : "Hold to close");
    hold.setAttribute("aria-disabled", !ask.ready);
  };
  return Object.assign(box, { hold, no });
}

// ---------- putting rows on the page ----------

/** Make `box` hold exactly `rows`, in order. Rows already there are moved, never made again. */
export function place(box, rows) {
  const focus = document.activeElement;
  const at = box.scrollTop;
  const keep = new Set(rows);
  for (const n of [...box.children]) if (!keep.has(n)) n.remove();
  let next = box.firstElementChild;
  for (const n of rows) {
    if (n === next) next = next.nextElementSibling;
    else box.insertBefore(n, next);
  }
  if (box.scrollTop !== at) box.scrollTop = at;
  if (focus !== document.activeElement && focus?.isConnected) focus.focus({ preventScroll: true });
}

/** The program list. draw() returns the jobs that had no row to stand in. */
export function programList(box, askNode) {
  let kept = new Map();
  return {
    draw({ shown, now, open, ask, jobs, locked }) {
      const used = new Map();
      const rows = [];
      const loose = new Set(jobs.values());
      const add = (k, make) => {
        const n = kept.get(k) ?? make();
        used.set(k, n);
        rows.push(n);
        return n;
      };
      const addJob = (job) => {
        loose.delete(job);
        add(`job\0${job.key}\0${job.number}`, () => jobRow(job)).update();
      };
      // A question or a closing message takes the place of the row it's about.
      const spot = (k, make) => {
        if (ask?.key === k) rows.push(askNode);
        else if (jobs.has(k)) addJob(jobs.get(k));
        else return add(k, make);
      };
      for (const s of shown.programs) {
        const p = now.programs.get(s.name);
        add(key("program", s.name), () => groupRow(s.name, "", true)).update(p, open.has(s.name));
        if (!open.has(s.name) || !s.folders) continue;
        const several = s.folders.length > 1;
        for (const f of s.folders) {
          const live = p?.folders?.find((x) => x.folder === f.folder)?.ids.length ?? (p && !p.folders ? f.ids.length : 0);
          const target = { name: s.name, folder: f.folder, id: null, key: key("all", s.name, f.folder) };
          const all = (wrap) => () => wrap(allButton(target));
          if (several) spot(target.key, all((b) => folderRow(f, b)))?.update(live, locked);
          for (const { id, pid } of f.ids) {
            const k = key("pid", s.name, f.folder, id);
            const x = !p ? null : !p.folders ? undefined : (now.ids.get(id) ?? null);
            spot(k, () => pidRow({ name: s.name, folder: f.folder, id, key: k }, pid))?.update(x, locked);
          }
          if (!several && !locked && (f.ids.length > 1 || ask?.key === target.key || jobs.has(target.key))) spot(target.key, all(allRow))?.update(live, locked);
        }
        for (const job of [...loose]) if (job.name === s.name) job.key === ask?.key ? loose.delete(job) : addJob(job);
      }
      // A row the mouse is on stays under it.
      const under = [...box.children].find((n) => n.matches(":hover"));
      const top = under?.offsetTop - box.scrollTop;
      place(box, rows);
      if (under?.isConnected) {
        const by = under.offsetTop - box.scrollTop - top;
        if (by) box.scrollTop += by;
      }
      kept = used;
      return [...loose];
    },
  };
}

/** Scroll only the list, and only as far as needed. */
export function reveal(box, n) {
  const a = box.getBoundingClientRect();
  const b = n.getBoundingClientRect();
  if (b.bottom > a.bottom) box.scrollTop += Math.ceil(b.bottom - a.bottom);
  else if (b.top < a.top) box.scrollTop -= Math.ceil(a.top - b.top);
}

export function moments(box, list) {
  box.replaceChildren(...list.map((s) => el("div", "moment", {}, el("div", "", {}, `${s.at}  ${s.why}`), el("div", "d", {}, s.busiest))));
}

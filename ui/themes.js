// Each theme: background, border, dividing line, text, dim text, bar track, accent, warning, alert.
export const THEMES = [
  ["Voltage", ["#05070c", "#1b2433", "#111826", "#e9f7ff", "#8fa3b8", "#1b2433", "#00e5ff", "#ffc23d", "#ff3d5a"], ["#eef5f9", "#cfdde7", "#e0eaf1", "#08131f", "#4d6072", "#d3e1ea", "#0088a8", "#8a5800", "#c8102e"]],
  ["Molten", ["#141518", "#2d2f35", "#1f2024", "#f2f3f5", "#9a9ea8", "#2d2f35", "#ff6a1a", "#ffe066", "#ff3355"], ["#f4f5f7", "#dcdee3", "#e9eaee", "#17181c", "#565a64", "#dfe1e6", "#e0560b", "#7a5600", "#c01635"]],
  ["Night Shift", ["#1a1b26", "#3b4261", "#24283b", "#c0caf5", "#a9b1d6", "#3b4261", "#7aa2f7", "#e0af68", "#f7768e"], ["#e1e2e7", "#c4c8da", "#d0d5e3", "#2f55a8", "#4c5a8a", "#c4c8da", "#2e7de9", "#7a5a2c", "#c4194f"]],
  ["Frostline Glacier", ["#1d2128", "#343b47", "#272d36", "#f2f4f8", "#aeb7c6", "#343b47", "#88c0d0", "#ebcb8b", "#ec8a93"], ["#fbfbfc", "#dfe2e6", "#eceef1", "#1f242c", "#4c566a", "#e2e5e9", "#4d78a6", "#765800", "#b8414d"]],
  ["Monolith", ["#0a0a0a", "#2a2a2a", "#1a1a1a", "#f5f5f5", "#9e9e9e", "#2a2a2a", "#f2f2f2", "#ffcc33", "#ff4d4d"], ["#fafafa", "#e0e0e0", "#ededed", "#0a0a0a", "#5c5c5c", "#e4e4e4", "#141414", "#8a5f00", "#cc1f1f"]],
  ["Clean Slate", ["#0d1117", "#30363d", "#21262d", "#e6edf3", "#8d96a0", "#30363d", "#4493f8", "#d29922", "#f85149"], ["#ffffff", "#d0d7de", "#eaeef2", "#1f2328", "#59636e", "#d8dee4", "#0969da", "#9a6700", "#d1242f"]],
  ["Deep Navy", ["#0a2540", "#1f3d5f", "#13304f", "#f6f9fc", "#a3b6cc", "#1f3d5f", "#8a84ff", "#ffc94d", "#ff6b81"], ["#f6f9fc", "#dbe3ec", "#e8eef5", "#0a2540", "#50617a", "#e1e8f0", "#635bff", "#8a5a00", "#c4213a"]],
  ["Violet Hour", ["#0f1011", "#2a2c31", "#1c1d20", "#f7f8f8", "#8a8f98", "#2a2c31", "#7c84e8", "#f2c94c", "#f2667a"], ["#f7f8f8", "#e0e1e4", "#ececee", "#0f1011", "#5b5f68", "#e3e4e8", "#5e6ad2", "#8a5d00", "#c8293f"]],
  ["Signal Green", ["#121212", "#2e2e2e", "#1f1f1f", "#ffffff", "#a7a7a7", "#2e2e2e", "#1ed760", "#ffcd4d", "#ff5c6c"], ["#ffffff", "#e2e2e2", "#efefef", "#121212", "#5e5e5e", "#e6e6e6", "#13a24a", "#8a5f00", "#d12f3a"]],
  ["Abyss", ["#03111a", "#16303d", "#0b1f2a", "#e6f6f8", "#8eaab3", "#16303d", "#36e2a0", "#ffc857", "#ff5a6e"], ["#eef6f7", "#cfe1e4", "#e0ecee", "#062433", "#4a6670", "#d4e5e8", "#0f8f66", "#855a00", "#c41d34"]],
];

const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const mix = (a, b, p) => "#" + rgb(a).map((x, i) => Math.round(x + (rgb(b)[i] - x) * p).toString(16).padStart(2, "0")).join("");
const light = (h) => {
  const [r, g, b] = rgb(h).map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};

export const systemDark = matchMedia("(prefers-color-scheme: dark)");
export const isDark = (mode) => (mode === "system" ? systemDark.matches : mode === "dark");

/** A theme as a CSS style value: "--bg:#…;--tx:#…". */
export function themeStyle(name, dark) {
  const [, d, l] = THEMES.find((t) => t[0] === name) ?? THEMES[5];
  const [bg, bd, rl, tx, dm, tr, ac, wn, bad] = dark ? d : l;
  const side = mix(bg, tx, 0.035);
  // Whichever of near-black and white reads better on the accent.
  const on = (light(ac) + 0.05) / 0.053 > 1.05 / (light(ac) + 0.05) ? "#0a0a0a" : "#ffffff";
  // Night Shift's light background is darker than the others, so the chosen page's button needs a different one to stay readable.
  const grey = name === "Night Shift" && !dark;
  const all = { bg, bd, rl, tx, dm, tr, ac, wn, bad, side, on, fld: dark ? side : bg, tab: grey ? rl : tr };
  return Object.entries(all).map(([k, v]) => `--${k}:${v}`).join(";");
}

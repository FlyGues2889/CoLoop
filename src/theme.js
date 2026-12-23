/* 主题模式（auto / light / dark）：与 index.html 首帧内联脚本保持同一套规则，
   设置页切换后立即写 localStorage、html[data-theme] 与 m3e-theme.scheme，并随系统明暗变化 */
const KEY = "coloop.theme";
const media =
  typeof window !== "undefined" && window.matchMedia
    ? window.matchMedia("(prefers-color-scheme: dark)")
    : null;

export function getThemeMode() {
  try {
    const v = localStorage.getItem(KEY);
    return v === "light" || v === "dark" ? v : "auto";
  } catch (_) {
    return "auto";
  }
}

export function resolveTheme(mode) {
  if (mode === "light" || mode === "dark") return mode;
  return media && media.matches ? "dark" : "light";
}

export function applyTheme(mode) {
  const resolved = resolveTheme(mode);
  document.documentElement.dataset.theme = resolved;
  const el = document.getElementById("theme");
  if (el) el.scheme = resolved;
  return resolved;
}

export function setThemeMode(mode) {
  const next = mode === "light" || mode === "dark" ? mode : "auto";
  try {
    localStorage.setItem(KEY, next);
  } catch (_) {}
  applyTheme(next);
  return next;
}

export function initTheme() {
  applyTheme(getThemeMode());
  const onChange = () => {
    if (getThemeMode() === "auto") applyTheme("auto");
  };
  if (media) {
    if (media.addEventListener) media.addEventListener("change", onChange);
    else if (media.addListener) media.addListener(onChange);
  }
}
import type { Theme } from "./api";

export const THEMES: { id: Theme; name: string; about: string }[] = [
  { id: "auto", name: "Reading room", about: "Light or dark, following your device" },
  { id: "reading-light", name: "Reading room · light", about: "Ledger paper and green baize" },
  { id: "reading-dark", name: "Reading room · dark", about: "After hours, by lamplight" },
  { id: "station", name: "Grading station", about: "Form ACME-7, rubber stamps" },
];

const KEY = "hfl.theme";

// Status bar color for the installed app; `auto` uses the media-queried defaults in index.html.
const BAR: Record<Exclude<Theme, "auto">, string> = {
  "reading-light": "#f1f2ec",
  "reading-dark": "#121815",
  station: "#e2a82a",
};

/** The last look this browser used, so the app doesn't flash another one before /api/me answers. */
export function cachedTheme(): Theme {
  try {
    const t = localStorage.getItem(KEY);
    if (THEMES.some((x) => x.id === t)) return t as Theme;
  } catch { /* ignore */ }
  return "auto";
}

export function applyTheme(t: Theme) {
  document.documentElement.dataset.skin = t;
  for (const m of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')) {
    m.content = t === "auto" ? m.dataset.auto! : BAR[t];
  }
  try { localStorage.setItem(KEY, t); } catch { /* ignore */ }
}

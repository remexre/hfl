// API base: "" when served by the API itself; set VITE_API_BASE for the extension build.
const BASE: string = import.meta.env.VITE_API_BASE ?? "";
const TOKEN_KEY = "hfl.token";

export type Msg = { role: "user" | "assistant" | "system"; content: string };
export type Task =
  | { id: number; kind: "completion_pref"; payload: { context: Msg[]; a: string; b: string } }
  | { id: number; kind: "pairwise"; payload: { criterion?: string; a: string; b: string } }
  | { id: number; kind: "rank4"; payload: { quality: string; items: string[] } }
  | { id: number; kind: "multilabel"; payload: { text: string; qualities: string[] } };
export type Theme = "auto" | "reading-light" | "reading-dark" | "station";
export type Me = { name: string; theme: Theme; balance: number; earned_total: number; streak: number };
export type Config =
  | { auth: "oidc"; client_id: string; authorization_endpoint: string; scope: string }
  // a trusted proxy (tailscale serve) identifies the user; there's no login or logout
  | { auth: "header" };

export class ApiError extends Error {
  constructor(public status: number, msg: string) {
    super(msg);
  }
}

export const getToken = () => {
  try { return localStorage.getItem(TOKEN_KEY); } catch { return null; }
};
export const setToken = (t: string | null) => {
  try { t ? localStorage.setItem(TOKEN_KEY, t) : localStorage.removeItem(TOKEN_KEY); } catch { /* ignore */ }
};

export async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const headers: Record<string, string> = {};
  const tok = getToken();
  if (tok) headers.Authorization = `Bearer ${tok}`;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const r = await fetch(`${BASE}/api${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new ApiError(r.status, j.error ?? r.statusText);
  return j as T;
}

export const api = {
  config: () => call<Config>("GET", "/config"),
  login: (code: string, code_verifier: string, redirect_uri: string) =>
    call<{ token: string; name: string }>("POST", "/auth/login", { code, code_verifier, redirect_uri }),
  logout: () => call("POST", "/auth/logout"),
  me: () => call<Me>("GET", "/me"),
  settings: (theme: Theme) => call<Me>("POST", "/me/settings", { theme }),
  next: (kind?: string) =>
    call<{ task: Task | null }>("GET", `/tasks/next${kind ? `?kind=${encodeURIComponent(kind)}` : ""}`),
  label: (task_id: number, answer: unknown, latency_ms: number) =>
    call<Me>("POST", "/labels", { task_id, answer, latency_ms }),
};

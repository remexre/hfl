// OIDC authorization-code + PKCE against Pocket ID. The API does the code exchange.
import { api, setToken } from "./api";

const PENDING = "hfl.pending";

function b64url(buf: ArrayBuffer | Uint8Array) {
  return btoa(String.fromCharCode(...new Uint8Array(buf)))
    .replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}
const rand = (n = 32) => b64url(crypto.getRandomValues(new Uint8Array(n)));

// Inside a browser extension we use identity.launchWebAuthFlow; otherwise a plain redirect.
const ext: any = (globalThis as any).browser ?? (globalThis as any).chrome;
const hasIdentity = !!ext?.identity?.launchWebAuthFlow;

export const redirectUri = () =>
  hasIdentity ? ext.identity.getRedirectURL() : location.origin + location.pathname;

export async function startLogin(): Promise<boolean> {
  const cfg = await api.config();
  if (cfg.auth !== "oidc") throw new Error("server doesn't use OIDC");
  const verifier = rand(48);
  const state = rand(16);
  const challenge = b64url(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier)));
  const url = new URL(cfg.authorization_endpoint);
  url.search = new URLSearchParams({
    response_type: "code",
    client_id: cfg.client_id,
    redirect_uri: redirectUri(),
    scope: cfg.scope,
    state,
    code_challenge: challenge,
    code_challenge_method: "S256",
  }).toString();

  if (hasIdentity) {
    const result: string = await ext.identity.launchWebAuthFlow({ url: url.toString(), interactive: true });
    return finish(new URL(result).searchParams, { verifier, state });
  }
  sessionStorage.setItem(PENDING, JSON.stringify({ verifier, state }));
  location.assign(url.toString());
  return false; // navigating away
}

/** If we've just been redirected back with ?code=..., finish the login. */
export async function maybeFinishLogin(): Promise<boolean> {
  const params = new URLSearchParams(location.search);
  if (!params.has("code") && !params.has("error")) return false;
  const raw = sessionStorage.getItem(PENDING);
  sessionStorage.removeItem(PENDING);
  history.replaceState(null, "", location.pathname);
  if (!raw) throw new Error("login state missing, please try again");
  return finish(params, JSON.parse(raw));
}

async function finish(params: URLSearchParams, p: { verifier: string; state: string }) {
  if (params.get("error")) throw new Error(params.get("error_description") ?? params.get("error")!);
  if (params.get("state") !== p.state) throw new Error("login state mismatch");
  const code = params.get("code");
  if (!code) throw new Error("no code in redirect");
  const { token } = await api.login(code, p.verifier, redirectUri());
  setToken(token);
  return true;
}

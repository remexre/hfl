# hfl: quick human-feedback labeling

Rust (axum + sqlite) API and a Preact SPA. Works on desktop and mobile, and is built so it can be embedded in a browser extension.

## Task kinds (JSONL import)

One JSON object per line: `{"kind", "payload", "target_labels"?}` (`target_labels` defaults to 3). See `sample/tasks.jsonl`.

| kind              | payload                                    | answer                         |
|-------------------|--------------------------------------------|--------------------------------|
| `completion_pref` | `{context:[{role,content}], a, b}`         | `{choice:"a"\|"b"}`            |
| `pairwise`        | `{criterion?, a, b}`                       | `{choice:"a"\|"b"}`            |
| `rank4`           | `{quality, items:[4 strings]}`             | `{choice:0..3}`                |
| `multilabel`      | `{text, qualities:[...]}`                  | `{answers:{quality:bool}}`     |

Any task can be skipped with `{skip:true}`, which earns no points and doesn't count toward `target_labels`.

## Running

    (cd web && npm install && npm run build)
    cd api
    cargo run -- import ../sample/tasks.jsonl
    cargo run -- serve --issuer https://id.example.com --client-id XXX --web-dir ../web/dist
    cargo run -- export > labels.jsonl

Settings can also come from `HFL_DB`, `HFL_BIND`, `HFL_ISSUER`, `HFL_CLIENT_ID`, `HFL_CLIENT_SECRET` and `HFL_WEB_DIR`.

In Pocket ID, create an OIDC client and register the SPA's URL as a redirect URI. Mark the client public (PKCE), or set `HFL_CLIENT_SECRET`. For the dev server (`npm run dev`) the SPA proxies `/api` to `127.0.0.1:8080`. For extensions, register `browser.identity.getRedirectURL()` as well and build with `VITE_API_BASE=https://your-host`.

## Auth and points

The SPA does auth-code + PKCE with Pocket ID. The API exchanges the code, reads `userinfo`, and issues its own opaque bearer token (stored hashed, 30-day expiry). Points are an append-only ledger: +1 per real label, negative entries for spends.

- `GET /api/me` returns `{name, balance, earned_total, streak}`
- `POST /api/me/spend` takes `{points, reason}` and returns 402 if the balance is too low

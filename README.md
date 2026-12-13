# hfl: quick human-feedback labeling

Rust (axum + sqlite) API and a Preact SPA. Works on desktop and mobile (installable as a PWA), and is built so it can be embedded in a browser extension.

## Task kinds (JSONL import)

One JSON object per line (see `sample/tasks.jsonl`):

    {"kind", "payload", "target_labels"?, "doc_id"?, "source"?, "model"?, "gold"?, "meta"?}

- `target_labels` defaults to 3.
- `doc_id`, `source`, `model` and `meta` (any JSON) are stored for joining labels back to your corpus. They are never sent to labelers, so e.g. the model name can't bias them.
- `gold` is an optional known-correct answer in the same shape as an answer (original option order). It is validated on import and used by `stats` to score each annotator. Gold tasks are shown like any other task.

| kind              | payload                                    | answer                         |
|-------------------|--------------------------------------------|--------------------------------|
| `completion_pref` | `{context:[{role,content}], a, b}`         | `{choice:"a"\|"b"}`            |
| `pairwise`        | `{criterion?, a, b}`                       | `{choice:"a"\|"b"}`            |
| `rank4`           | `{quality, items:[4 strings]}`             | `{choice:0..3}`                |
| `multilabel`      | `{text, qualities:[...]}`                  | `{answers:{quality:bool}}`     |

Option order is shuffled per (task, user) to avoid position bias: the A/B sides of `completion_pref` and `pairwise`, and the four items of `rank4`. Stored answers are always in the **original** order, and each label records `shown_order` (`shown_order[i]` = original index of the option shown at position `i`). Labels made before this existed have `shown_order: null` and were shown unshuffled.

Any task can be skipped with `{skip:true}`, which earns no points and doesn't count toward `target_labels`.

## Running

`nix develop` has everything needed.

    (cd web && npm install && npm run build)
    cd api
    cargo run -- import ../sample/tasks.jsonl
    cargo run -- serve --issuer https://id.example.com --client-id XXX --web-dir ../web/dist
    cargo run -- serve --user-header Tailscale-User-Login --name-header Tailscale-User-Name --web-dir ../web/dist
    cargo run -- export > labels.jsonl   # one line per label, with task metadata and shown_order
    cargo run -- stats                   # agreement, alpha, per-annotator latency and gold accuracy

`--fast-ms` (default 1000) sets the threshold below which a label is flagged `suspect_fast` in `export` and counted as fast in `stats`. It is a flat cutoff, not scaled to passage length.

`import -` reads tasks from stdin.

Settings can also come from `HFL_DB`, `HFL_BIND`, `HFL_ISSUER`, `HFL_CLIENT_ID`, `HFL_CLIENT_SECRET`, `HFL_REQUIRE_GROUP`, `HFL_USER_HEADER`, `HFL_NAME_HEADER` and `HFL_WEB_DIR`.

For OIDC, in Pocket ID, create an OIDC client and register the SPA's URL as a redirect URI. Mark the client public (PKCE), or set `HFL_CLIENT_SECRET`. `--require-group labelers` only lets members of that Pocket ID group log in. For the dev server (`npm run dev`) the SPA proxies `/api` to `127.0.0.1:8080`. For extensions, register `browser.identity.getRedirectURL()` as well and build with `VITE_API_BASE=https://your-host`.

## Nix

`nix build` builds the API with the SPA bundled in (`HFL_WEB_DIR` defaults to it). `nixosModules.default` runs it as a service on localhost, for a TLS proxy like nginx to sit in front of:

    services.hfl = {
      enable = true;
      oidc = {
        issuer = "https://id.example.com";
        clientId = "...";             # public client, callback https://hfl.example.com/
        requireGroup = "labelers";
      };
    };

Without `oidc`, the module uses header auth with tailscale serve's identity headers, and `tailscaleService = "hfl"` serves it at `https://hfl.<tailnet>.ts.net`. `hfl-ctl` runs the CLI as the service user against the service's database, e.g. `hfl-ctl import - < tasks.jsonl` or `hfl-ctl export > labels.jsonl`.

`nix flake check` runs a NixOS VM test of the module in both auth modes, with a fake OIDC issuer.

## Auth and points

There are two auth modes, picked by the flags to `serve`:

- **Header**: `--user-header` names a request header holding the user's login, set by a trusted proxy. `tailscale serve` sets `Tailscale-User-Login` and `Tailscale-User-Name`, and strips any copies the client sent. hfl must only listen on localhost in this mode. The header acts like a cookie, so CORS is off and the browser extension can't call the API.
- **OIDC**: the SPA does auth-code + PKCE with Pocket ID. The API exchanges the code, reads `userinfo`, and issues its own opaque bearer token (stored hashed, 30-day expiry).

Points are an append-only ledger: +1 per real label, negative entries for spends.

- `GET /api/me` returns `{name, theme, balance, earned_total, streak}`
- `POST /api/me/settings` takes `{theme}`, one of `auto`, `reading-light`, `reading-dark` or `station`, and returns the same as `/api/me`
- `POST /api/me/spend` takes `{points, reason}` and returns 402 if the balance is too low

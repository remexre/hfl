mod db;
mod stats;
mod tasks;

use std::{
    io::{BufRead, Write},
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{FromRequestParts, Query, State},
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use clap::{Parser, Subcommand};
use rand::RngCore;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower_http::{cors::CorsLayer, services::ServeDir};

const SESSION_SECS: i64 = 60 * 60 * 24 * 30;
/// Looks the SPA knows how to draw. `auto` follows the system's light/dark setting.
const THEMES: &[&str] = &["auto", "reading-light", "reading-dark", "station"];

#[derive(Parser)]
struct Cli {
    /// SQLite database path.
    #[arg(long, env = "HFL_DB", default_value = "hfl.db", global = true)]
    db: String,
    /// Labels answered faster than this (ms) are flagged as suspect in `export` and `stats`.
    #[arg(long, default_value_t = 1000, global = true)]
    fast_ms: i64,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the HTTP server.
    Serve {
        #[arg(long, env = "HFL_BIND", default_value = "127.0.0.1:8080")]
        bind: String,
        /// OIDC issuer URL (your Pocket ID instance).
        #[arg(long, env = "HFL_ISSUER", required_unless_present = "user_header", requires = "client_id")]
        issuer: Option<String>,
        #[arg(long, env = "HFL_CLIENT_ID")]
        client_id: Option<String>,
        /// Only needed if the Pocket ID client is not marked public.
        #[arg(long, env = "HFL_CLIENT_SECRET")]
        client_secret: Option<String>,
        /// Only let members of this Pocket ID group log in (checked against the `groups` claim).
        #[arg(long, env = "HFL_REQUIRE_GROUP", requires = "issuer")]
        require_group: Option<String>,
        /// Instead of OIDC, trust this request header as the user's login. Only for use behind a
        /// proxy that sets it and strips it from incoming requests, like `tailscale serve` with
        /// `Tailscale-User-Login`; listen on localhost only.
        #[arg(long, env = "HFL_USER_HEADER", conflicts_with = "issuer")]
        user_header: Option<String>,
        /// Display name header to go with --user-header, e.g. `Tailscale-User-Name`.
        #[arg(long, env = "HFL_NAME_HEADER", requires = "user_header")]
        name_header: Option<String>,
        /// Directory of built SPA files to serve.
        #[arg(long, env = "HFL_WEB_DIR")]
        web_dir: Option<String>,
    },
    /// Import tasks from JSONL:
    /// {"kind", "payload", "target_labels"?, "doc_id"?, "source"?, "model"?, "gold"?, "meta"?}
    Import {
        /// `-` for stdin.
        file: String,
    },
    /// Export labels as JSONL to stdout.
    Export,
    /// Print inter-annotator agreement, per-annotator quality, and gold accuracy.
    Stats,
}

struct Oidc {
    issuer: String,
    client_id: String,
    client_secret: Option<String>,
    require_group: Option<String>,
    auth_endpoint: String,
    token_endpoint: String,
    userinfo_endpoint: String,
}

enum Auth {
    Oidc(Oidc),
    Header { user: String, name: Option<String> },
}

struct App {
    db: Mutex<Connection>,
    auth: Auth,
    http: reqwest::Client,
}
type S = State<Arc<App>>;

// ---------- errors ----------

struct ApiErr(StatusCode, String);
impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}
impl<E: std::fmt::Display> From<E> for ApiErr {
    fn from(e: E) -> Self {
        eprintln!("internal error: {e}");
        ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
    }
}
fn bad(msg: impl Into<String>) -> ApiErr {
    ApiErr(StatusCode::BAD_REQUEST, msg.into())
}
type R<T> = std::result::Result<Json<T>, ApiErr>;

// ---------- auth extractor ----------

fn hash_token(t: &str) -> String {
    hex::encode(Sha256::digest(t.as_bytes()))
}
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

struct User {
    id: i64,
    name: String,
}

impl FromRequestParts<Arc<App>> for User {
    type Rejection = ApiErr;
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, ApiErr> {
        let unauth = || ApiErr(StatusCode::UNAUTHORIZED, "unauthorized".into());
        if let Auth::Header { user, name } = &app.auth {
            let header = |h: &str| parts.headers.get(h).and_then(|v| v.to_str().ok()).filter(|v| !v.is_empty());
            let login = header(user).ok_or_else(unauth)?;
            let name = name.as_deref().and_then(header).map(decode_words);
            let name = name.as_deref().unwrap_or(login);
            let id = upsert_user(&app.db.lock().unwrap(), login, name)?;
            return Ok(User { id, name: name.to_string() });
        }
        let Some(tok) = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
        else {
            return Err(unauth());
        };
        let db = app.db.lock().unwrap();
        let u = db
            .query_row(
                "SELECT u.id, u.name FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.token_hash = ? AND s.expires > ?",
                params![hash_token(tok), now()],
                |r| Ok(User { id: r.get(0)?, name: r.get(1)? }),
            )
            .optional()?;
        u.ok_or_else(unauth)
    }
}

/// Decodes RFC 2047 `=?utf-8?q?...?=` words, which `tailscale serve` uses for non-ASCII names.
fn decode_words(s: &str) -> String {
    fn q_word(w: &str) -> Option<String> {
        let rest = w.strip_prefix("=?")?.strip_suffix("?=")?;
        let (charset, rest) = rest.split_once('?')?;
        let (enc, text) = rest.split_once('?')?;
        if !charset.eq_ignore_ascii_case("utf-8") || !enc.eq_ignore_ascii_case("q") {
            return None;
        }
        let mut out = Vec::new();
        let mut bytes = text.bytes();
        while let Some(b) = bytes.next() {
            out.push(match b {
                b'_' => b' ',
                b'=' => u8::from_str_radix(std::str::from_utf8(&[bytes.next()?, bytes.next()?]).ok()?, 16).ok()?,
                b => b,
            });
        }
        String::from_utf8(out).ok()
    }
    // Whitespace between two encoded words is dropped (RFC 2047 section 6.2).
    let mut out = String::new();
    let mut prev_encoded = false;
    for w in s.split(' ') {
        match q_word(w) {
            Some(d) => {
                if !prev_encoded && !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(&d);
                prev_encoded = true;
            }
            None => {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(w);
                prev_encoded = false;
            }
        }
    }
    out
}

fn upsert_user(db: &Connection, sub: &str, name: &str) -> Result<i64> {
    db.execute(
        "INSERT INTO users (sub, name) VALUES (?, ?)
         ON CONFLICT(sub) DO UPDATE SET name = excluded.name WHERE name IS NOT excluded.name",
        params![sub, name],
    )?;
    Ok(db.query_row("SELECT id FROM users WHERE sub = ?", params![sub], |r| r.get(0))?)
}

// ---------- handlers ----------

async fn config(State(app): S) -> Json<Value> {
    Json(match &app.auth {
        Auth::Oidc(o) => json!({
            "auth": "oidc",
            "issuer": o.issuer,
            "client_id": o.client_id,
            "authorization_endpoint": o.auth_endpoint,
            "scope": if o.require_group.is_some() { "openid profile groups" } else { "openid profile" },
        }),
        Auth::Header { .. } => json!({ "auth": "header" }),
    })
}

#[derive(Deserialize)]
struct LoginReq {
    code: String,
    code_verifier: String,
    redirect_uri: String,
}

async fn login(State(app): S, Json(req): Json<LoginReq>) -> R<Value> {
    let Auth::Oidc(o) = &app.auth else {
        return Err(bad("not using OIDC"));
    };
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", &req.code),
        ("code_verifier", &req.code_verifier),
        ("redirect_uri", &req.redirect_uri),
        ("client_id", &o.client_id),
    ];
    if let Some(s) = &o.client_secret {
        form.push(("client_secret", s));
    }
    let resp = app.http.post(&o.token_endpoint).form(&form).send().await?;
    if !resp.status().is_success() {
        eprintln!("token exchange failed: {}", resp.text().await.unwrap_or_default());
        return Err(ApiErr(StatusCode::UNAUTHORIZED, "login failed".into()));
    }
    let tok: Value = resp.json().await?;
    let access = tok["access_token"].as_str().context("no access_token")?;
    // Fetched directly from the issuer over TLS, so no JWT validation needed.
    let info: Value = app
        .http
        .get(&o.userinfo_endpoint)
        .bearer_auth(access)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let sub = info["sub"].as_str().context("no sub")?;
    if let Some(group) = &o.require_group {
        let groups = info["groups"].as_array().map(Vec::as_slice).unwrap_or_default();
        if !groups.iter().any(|g| g.as_str() == Some(group)) {
            eprintln!("login refused for {sub}: not in {group} (groups: {})", info["groups"]);
            return Err(ApiErr(StatusCode::FORBIDDEN, format!("you're not in the {group} group")));
        }
    }
    let name = info["preferred_username"]
        .as_str()
        .or(info["name"].as_str())
        .unwrap_or(sub);

    let mut raw = [0u8; 32];
    rand::rng().fill_bytes(&mut raw);
    let token = hex::encode(raw);
    let db = app.db.lock().unwrap();
    let uid = upsert_user(&db, sub, name)?;
    db.execute("DELETE FROM sessions WHERE expires < ?", params![now()])?;
    db.execute(
        "INSERT INTO sessions (token_hash, user_id, expires) VALUES (?, ?, ?)",
        params![hash_token(&token), uid, now() + SESSION_SECS],
    )?;
    Ok(Json(json!({ "token": token, "name": name })))
}

async fn logout(State(app): S, parts: Parts) -> R<Value> {
    if let Some(tok) = parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        app.db
            .lock()
            .unwrap()
            .execute("DELETE FROM sessions WHERE token_hash = ?", params![hash_token(tok)])?;
    }
    Ok(Json(json!({})))
}

fn me_json(db: &Connection, u: &User) -> Result<Value> {
    let theme: Option<String> =
        db.query_row("SELECT theme FROM users WHERE id = ?", params![u.id], |r| r.get(0))?;
    Ok(json!({
        "name": u.name,
        "theme": theme.unwrap_or_else(|| "auto".into()),
        "balance": db::balance(db, u.id)?,
        "earned_total": db::earned_total(db, u.id)?,
        "streak": db::streak(db, u.id)?,
    }))
}

async fn me(State(app): S, u: User) -> R<Value> {
    let db = app.db.lock().unwrap();
    Ok(Json(me_json(&db, &u)?))
}

#[derive(Deserialize)]
struct SpendReq {
    points: i64,
    reason: String,
}

async fn spend(State(app): S, u: User, Json(req): Json<SpendReq>) -> R<Value> {
    if req.points <= 0 {
        return Err(bad("points must be positive"));
    }
    let mut db = app.db.lock().unwrap();
    let tx = db.transaction()?;
    let bal = db::balance(&tx, u.id)?;
    if bal < req.points {
        return Err(ApiErr(StatusCode::PAYMENT_REQUIRED, "insufficient points".into()));
    }
    tx.execute(
        "INSERT INTO ledger (user_id, delta, reason) VALUES (?, ?, ?)",
        params![u.id, -req.points, format!("spend: {}", req.reason)],
    )?;
    tx.commit()?;
    Ok(Json(me_json(&db, &u)?))
}

#[derive(Deserialize)]
struct SettingsReq {
    theme: String,
}

async fn settings(State(app): S, u: User, Json(req): Json<SettingsReq>) -> R<Value> {
    if !THEMES.contains(&req.theme.as_str()) {
        return Err(bad(format!("theme must be one of {THEMES:?}")));
    }
    let db = app.db.lock().unwrap();
    db.execute("UPDATE users SET theme = ? WHERE id = ?", params![req.theme, u.id])?;
    Ok(Json(me_json(&db, &u)?))
}

#[derive(Deserialize)]
struct NextQuery {
    kind: Option<String>,
}

async fn next_task(State(app): S, u: User, Query(q): Query<NextQuery>) -> R<Value> {
    let db = app.db.lock().unwrap();
    // Tasks this user hasn't answered (labels or skips) that still need labels.
    // Skips are stored as labels with {"skip":true} but don't count toward the target.
    let row = db
        .query_row(
            "SELECT t.id, t.kind, t.payload FROM tasks t
             WHERE (?1 IS NULL OR t.kind = ?1)
               AND NOT EXISTS (SELECT 1 FROM labels l WHERE l.task_id = t.id AND l.user_id = ?2)
               AND (SELECT COUNT(*) FROM labels l
                    WHERE l.task_id = t.id AND json_extract(l.answer, '$.skip') IS NOT 1)
                   < t.target_labels
             ORDER BY RANDOM() LIMIT 1",
            params![q.kind, u.id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
        )
        .optional()?;
    Ok(Json(match row {
        Some((id, kind, payload)) => {
            let mut payload = serde_json::from_str::<Value>(&payload)?;
            if let Some(p) = tasks::perm(&kind, id, u.id) {
                tasks::apply_perm(&kind, &mut payload, &p);
            }
            json!({ "task": { "id": id, "kind": kind, "payload": payload } })
        }
        None => json!({ "task": null }),
    }))
}

#[derive(Deserialize)]
struct LabelReq {
    task_id: i64,
    answer: Value,
    latency_ms: Option<i64>,
}

async fn submit_label(State(app): S, u: User, Json(req): Json<LabelReq>) -> R<Value> {
    let mut db = app.db.lock().unwrap();
    let tx = db.transaction()?;
    let (kind, payload): (String, String) = tx
        .query_row("SELECT kind, payload FROM tasks WHERE id = ?", params![req.task_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?
        .ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "no such task".into()))?;
    let payload: Value = serde_json::from_str(&payload)?;
    // The labeler answered in the shuffled order they were shown; store the original order.
    let real = tasks::validate_answer(&kind, &payload, &req.answer).map_err(bad)?;
    let perm = tasks::perm(&kind, req.task_id, u.id).filter(|_| real);
    let answer = match &perm {
        Some(p) => tasks::unmap_answer(&kind, &req.answer, p),
        None => req.answer.clone(),
    };
    let n = tx.execute(
        "INSERT OR IGNORE INTO labels (task_id, user_id, answer, latency_ms, perm) VALUES (?, ?, ?, ?, ?)",
        params![
            req.task_id,
            u.id,
            answer.to_string(),
            req.latency_ms,
            perm.map(|p| serde_json::to_string(&p).unwrap())
        ],
    )?;
    if n == 0 {
        return Err(ApiErr(StatusCode::CONFLICT, "already answered".into()));
    }
    if real {
        tx.execute(
            "INSERT INTO ledger (user_id, delta, reason) VALUES (?, 1, ?)",
            params![u.id, format!("label task {}", req.task_id)],
        )?;
    }
    tx.commit()?;
    Ok(Json(me_json(&db, &u)?))
}

// ---------- CLI commands ----------

fn import(path: &str, db: &str) -> Result<()> {
    let mut c = db::open(db)?;
    let tx = c.transaction()?;
    let mut n = 0;
    let input: Box<dyn BufRead> = match path {
        "-" => Box::new(std::io::stdin().lock()),
        _ => Box::new(std::io::BufReader::new(std::fs::File::open(path)?)),
    };
    for (i, line) in input.lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line).with_context(|| format!("line {}", i + 1))?;
        let kind = v["kind"].as_str().context("missing kind")?;
        tasks::validate_payload(kind, &v["payload"])
            .map_err(|e| anyhow::anyhow!("line {}: {e}", i + 1))?;
        let target = v["target_labels"].as_i64().unwrap_or(3);
        let gold = match &v["gold"] {
            Value::Null => None,
            g => {
                if !tasks::validate_answer(kind, &v["payload"], g)
                    .map_err(|e| anyhow::anyhow!("line {}: gold: {e}", i + 1))?
                {
                    anyhow::bail!("line {}: gold can't be a skip", i + 1);
                }
                Some(g.to_string())
            }
        };
        let text = |k: &str| v[k].as_str().map(str::to_owned);
        let meta = (!v["meta"].is_null()).then(|| v["meta"].to_string());
        tx.execute(
            "INSERT INTO tasks (kind, payload, target_labels, doc_id, source, model, gold, meta)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![kind, v["payload"].to_string(), target, text("doc_id"), text("source"), text("model"), gold, meta],
        )?;
        n += 1;
    }
    tx.commit()?;
    eprintln!("imported {n} tasks");
    Ok(())
}

fn export(db: &str, fast_ms: i64) -> Result<()> {
    let c = db::open(db)?;
    let mut st = c.prepare(
        "SELECT l.id, l.task_id, t.kind, t.payload, u.sub, l.answer, l.latency_ms, l.created,
                l.perm, t.doc_id, t.source, t.model, t.gold, t.meta
         FROM labels l JOIN tasks t ON t.id = l.task_id JOIN users u ON u.id = l.user_id
         ORDER BY l.id",
    )?;
    let json_col = |s: Option<String>| -> Result<Value> {
        Ok(match s {
            Some(s) => serde_json::from_str(&s)?,
            None => Value::Null,
        })
    };
    let mut out = std::io::stdout().lock();
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let latency: Option<i64> = r.get(6)?;
        let line = json!({
            "label_id": r.get::<_, i64>(0)?,
            "task_id": r.get::<_, i64>(1)?,
            "kind": r.get::<_, String>(2)?,
            "payload": json_col(r.get(3)?)?,
            "annotator": r.get::<_, String>(4)?,
            // In the payload's original option order (see `shown_order`).
            "answer": json_col(r.get(5)?)?,
            "latency_ms": latency,
            "suspect_fast": latency.is_some_and(|l| l < fast_ms),
            "created": r.get::<_, i64>(7)?,
            // shown_order[i] = original index of the option shown at position i.
            "shown_order": json_col(r.get(8)?)?,
            "doc_id": r.get::<_, Option<String>>(9)?,
            "source": r.get::<_, Option<String>>(10)?,
            "model": r.get::<_, Option<String>>(11)?,
            "gold": json_col(r.get(12)?)?,
            "meta": json_col(r.get(13)?)?,
        });
        writeln!(out, "{line}")?;
    }
    Ok(())
}

async fn discover(
    http: &reqwest::Client,
    issuer: String,
    client_id: String,
    client_secret: Option<String>,
    require_group: Option<String>,
) -> Result<Oidc> {
    let issuer = issuer.trim_end_matches('/').to_string();
    let disco: Value = http
        .get(format!("{issuer}/.well-known/openid-configuration"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("OIDC discovery")?;
    let ep = |k: &str| -> Result<String> {
        Ok(disco[k].as_str().with_context(|| format!("discovery missing {k}"))?.to_string())
    };
    Ok(Oidc {
        auth_endpoint: ep("authorization_endpoint")?,
        token_endpoint: ep("token_endpoint")?,
        userinfo_endpoint: ep("userinfo_endpoint")?,
        issuer,
        client_id,
        client_secret,
        require_group,
    })
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Import { file } => import(&file, &cli.db),
        Cmd::Export => export(&cli.db, cli.fast_ms),
        Cmd::Stats => stats::run(&cli.db, cli.fast_ms),
        Cmd::Serve { bind, issuer, client_id, client_secret, require_group, user_header, name_header, web_dir } => {
            let http = reqwest::Client::new();
            let auth = match (user_header, issuer, client_id) {
                (Some(user), _, _) => Auth::Header { user, name: name_header },
                (None, Some(issuer), Some(client_id)) => {
                    Auth::Oidc(discover(&http, issuer, client_id, client_secret, require_group).await?)
                }
                // clap requires one or the other
                _ => unreachable!(),
            };
            let cors = matches!(auth, Auth::Oidc(_));
            let app = Arc::new(App { db: Mutex::new(db::open(&cli.db)?), auth, http });
            let api = Router::new()
                .route("/config", get(config))
                .route("/auth/login", post(login))
                .route("/auth/logout", post(logout))
                .route("/me", get(me))
                .route("/me/settings", post(settings))
                .route("/me/spend", post(spend))
                .route("/tasks/next", get(next_task))
                .route("/labels", post(submit_label));
            let mut router = Router::new().nest("/api", api);
            if let Some(dir) = web_dir {
                // SPA fallback: unknown paths serve index.html.
                let index = format!("{dir}/index.html");
                router = router.fallback_service(
                    ServeDir::new(dir).fallback(tower_http::services::ServeFile::new(index)),
                );
            }
            // Bearer tokens (no cookies), so permissive CORS is fine and lets the extension call us.
            // Header auth is ambient like a cookie, though: any page the user visits could make
            // requests as them, so stay same-origin.
            if cors {
                router = router.layer(CorsLayer::permissive());
            }
            let router = router.with_state(app);
            let l = tokio::net::TcpListener::bind(&bind).await?;
            eprintln!("listening on {bind}");
            axum::serve(l, router).await?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_tailscale_names() {
        assert_eq!(decode_words("Amy Ringo"), "Amy Ringo");
        assert_eq!(decode_words("=?utf-8?q?Ren=C3=A9e_D?="), "Renée D");
        // Go's mime.QEncoding splits long names into several words separated by spaces.
        assert_eq!(decode_words("=?utf-8?q?Ren=C3=A9e?= =?utf-8?q?_D?="), "Renée D");
        assert_eq!(decode_words("=?utf-8?q?bad=Z?="), "=?utf-8?q?bad=Z?=");
    }
}

use anyhow::Result;
use rusqlite::{Connection, params};

pub const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS users (
  id INTEGER PRIMARY KEY,
  sub TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  created INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE IF NOT EXISTS sessions (
  token_hash TEXT PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id),
  expires INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS tasks (
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL,
  payload TEXT NOT NULL,
  target_labels INTEGER NOT NULL DEFAULT 3,
  created INTEGER NOT NULL DEFAULT (unixepoch()),
  doc_id TEXT,
  source TEXT,
  model TEXT,
  gold TEXT,
  meta TEXT
);
CREATE TABLE IF NOT EXISTS labels (
  id INTEGER PRIMARY KEY,
  task_id INTEGER NOT NULL REFERENCES tasks(id),
  user_id INTEGER NOT NULL REFERENCES users(id),
  answer TEXT NOT NULL,
  latency_ms INTEGER,
  created INTEGER NOT NULL DEFAULT (unixepoch()),
  perm TEXT,
  UNIQUE (task_id, user_id)
);
CREATE TABLE IF NOT EXISTS ledger (
  id INTEGER PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id),
  delta INTEGER NOT NULL,
  reason TEXT NOT NULL,
  created INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX IF NOT EXISTS ledger_user ON ledger(user_id);
CREATE INDEX IF NOT EXISTS labels_user ON labels(user_id);
";

/// Columns added after the first version; databases created earlier get them via ALTER TABLE.
const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("tasks", "doc_id", "TEXT"),
    ("tasks", "source", "TEXT"),
    ("tasks", "model", "TEXT"),
    ("tasks", "gold", "TEXT"),
    ("tasks", "meta", "TEXT"),
    ("labels", "perm", "TEXT"),
    ("users", "theme", "TEXT"),
];

fn migrate(c: &Connection) -> Result<()> {
    for (table, col, ty) in ADDED_COLUMNS {
        let have: bool = c.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info(?) WHERE name = ?",
            params![table, col],
            |r| r.get(0),
        )?;
        if !have {
            c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {col} {ty}"))?;
        }
    }
    Ok(())
}

pub fn open(path: &str) -> Result<Connection> {
    let c = Connection::open(path)?;
    // So `import` doesn't fail with SQLITE_BUSY while `serve` is running.
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    c.execute_batch(SCHEMA)?;
    migrate(&c)?;
    // Needs the doc_id column, which an older database only gets from migrate().
    c.execute_batch("CREATE INDEX IF NOT EXISTS tasks_doc ON tasks(doc_id)")?;
    Ok(c)
}

pub fn balance(c: &Connection, user: i64) -> Result<i64> {
    Ok(c.query_row(
        "SELECT COALESCE(SUM(delta), 0) FROM ledger WHERE user_id = ?",
        params![user],
        |r| r.get(0),
    )?)
}

pub fn earned_total(c: &Connection, user: i64) -> Result<i64> {
    Ok(c.query_row(
        "SELECT COALESCE(SUM(delta), 0) FROM ledger WHERE user_id = ? AND delta > 0",
        params![user],
        |r| r.get(0),
    )?)
}

/// Consecutive UTC days (ending today or yesterday) with at least one label.
pub fn streak(c: &Connection, user: i64) -> Result<i64> {
    let mut st = c.prepare(
        "SELECT DISTINCT created / 86400 FROM labels WHERE user_id = ? ORDER BY 1 DESC",
    )?;
    let days: Vec<i64> = st
        .query_map(params![user], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    let today = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64
        / 86400;
    let mut expect = match days.first() {
        Some(&d) if d == today || d == today - 1 => d,
        _ => return Ok(0),
    };
    let mut n = 0;
    for d in days {
        if d != expect {
            break;
        }
        n += 1;
        expect -= 1;
    }
    Ok(n)
}

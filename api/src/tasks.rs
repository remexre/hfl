//! Task kinds and validation of payloads / answers.
//!
//! - `completion_pref`: `{context: [{role, content}], a, b}` -> `{choice: "a"|"b"}`
//! - `pairwise`:        `{criterion?, a, b}`                 -> `{choice: "a"|"b"}`
//! - `rank4`:           `{quality, items: [4 strings]}`      -> `{choice: 0..=3}`
//! - `multilabel`:      `{text, qualities: [strings]}`       -> `{answers: {quality: bool}}`
//!
//! Any task may instead be answered with `{skip: true}` (no points).

use serde_json::Value;

fn is_str(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.is_empty())
}

pub fn validate_payload(kind: &str, p: &Value) -> Result<(), String> {
    match kind {
        "completion_pref" => {
            let ctx = p["context"].as_array().ok_or("context must be an array")?;
            if ctx.is_empty() {
                return Err("context is empty".into());
            }
            for m in ctx {
                if !matches!(m["role"].as_str(), Some("user" | "assistant" | "system"))
                    || !is_str(&m["content"])
                {
                    return Err("bad context message".into());
                }
            }
            if is_str(&p["a"]) && is_str(&p["b"]) {
                Ok(())
            } else {
                Err("a and b must be non-empty strings".into())
            }
        }
        "pairwise" => {
            if is_str(&p["a"]) && is_str(&p["b"]) {
                Ok(())
            } else {
                Err("a and b must be non-empty strings".into())
            }
        }
        "rank4" => {
            let items = p["items"].as_array().ok_or("items must be an array")?;
            if items.len() != 4 || !items.iter().all(is_str) {
                return Err("items must be 4 non-empty strings".into());
            }
            if is_str(&p["quality"]) {
                Ok(())
            } else {
                Err("quality required".into())
            }
        }
        "multilabel" => {
            let qs = p["qualities"].as_array().ok_or("qualities must be an array")?;
            if qs.is_empty() || !qs.iter().all(is_str) {
                return Err("qualities must be non-empty strings".into());
            }
            if is_str(&p["text"]) {
                Ok(())
            } else {
                Err("text required".into())
            }
        }
        _ => Err(format!("unknown kind {kind:?}")),
    }
}

/// Returns Ok(true) if the answer is a real label, Ok(false) if it's a skip.
pub fn validate_answer(kind: &str, payload: &Value, a: &Value) -> Result<bool, String> {
    if a["skip"] == Value::Bool(true) {
        return Ok(false);
    }
    match kind {
        "completion_pref" | "pairwise" => match a["choice"].as_str() {
            Some("a" | "b") => Ok(true),
            _ => Err("choice must be \"a\" or \"b\"".into()),
        },
        "rank4" => match a["choice"].as_u64() {
            Some(0..=3) => Ok(true),
            _ => Err("choice must be 0..=3".into()),
        },
        "multilabel" => {
            let obj = a["answers"].as_object().ok_or("answers must be an object")?;
            let qs = payload["qualities"].as_array().unwrap();
            if obj.len() != qs.len()
                || !qs
                    .iter()
                    .all(|q| obj.get(q.as_str().unwrap()).is_some_and(Value::is_boolean))
            {
                return Err("answers must have a boolean for every quality".into());
            }
            Ok(true)
        }
        _ => Err("unknown kind".into()),
    }
}

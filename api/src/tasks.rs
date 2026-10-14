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

// ---------- presentation order ----------
//
// To avoid position bias, the order in which a labeler sees the options is a deterministic
// shuffle of (task, user). The permutation is stored with the label, and the stored answer is
// always in the task's *original* (as-imported) order.

use sha2::{Digest, Sha256};

/// `perm[i]` = original index of the option shown at position `i`.
pub fn perm(kind: &str, task_id: i64, user_id: i64) -> Option<Vec<usize>> {
    let n = match kind {
        "completion_pref" | "pairwise" => 2,
        "rank4" => 4,
        _ => return None,
    };
    let h = Sha256::digest(format!("hfl-perm:{task_id}:{user_id}"));
    let mut p: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        p.swap(i, h[i] as usize % (i + 1));
    }
    Some(p)
}

/// Reorders the options in `payload` into the order the labeler should see them.
pub fn apply_perm(kind: &str, payload: &mut Value, perm: &[usize]) {
    match kind {
        "completion_pref" | "pairwise" => {
            let orig = [payload["a"].clone(), payload["b"].clone()];
            payload["a"] = orig[perm[0]].clone();
            payload["b"] = orig[perm[1]].clone();
        }
        "rank4" => {
            let orig = payload["items"].as_array().unwrap().clone();
            payload["items"] = Value::Array(perm.iter().map(|&i| orig[i].clone()).collect());
        }
        _ => {}
    }
}

/// Converts a (validated, non-skip) answer given in displayed order to original order.
pub fn unmap_answer(kind: &str, answer: &Value, perm: &[usize]) -> Value {
    match kind {
        "completion_pref" | "pairwise" => {
            let shown = usize::from(answer["choice"] == "b");
            serde_json::json!({ "choice": if perm[shown] == 0 { "a" } else { "b" } })
        }
        "rank4" => {
            let shown = answer["choice"].as_u64().unwrap() as usize;
            serde_json::json!({ "choice": perm[shown] })
        }
        _ => answer.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn perm_roundtrip_and_balance() {
        let mut flipped = 0;
        for uid in 0..400 {
            let p = perm("pairwise", 7, uid).unwrap();
            let mut payload = json!({"a": "first", "b": "second"});
            apply_perm("pairwise", &mut payload, &p);
            // pick whichever option displays "first" and check it maps back to "a"
            let shown = if payload["a"] == "first" { "a" } else { "b" };
            flipped += usize::from(shown == "b");
            assert_eq!(unmap_answer("pairwise", &json!({"choice": shown}), &p), json!({"choice": "a"}));
        }
        assert!((150..250).contains(&flipped), "flipped {flipped}/400");
    }

    #[test]
    fn rank4_roundtrip() {
        for uid in 0..50 {
            let p = perm("rank4", 3, uid).unwrap();
            let mut s: Vec<_> = p.clone();
            s.sort();
            assert_eq!(s, [0, 1, 2, 3]);
            let mut payload = json!({"items": ["w", "x", "y", "z"]});
            apply_perm("rank4", &mut payload, &p);
            let shown = payload["items"].as_array().unwrap().iter().position(|v| v == "y").unwrap();
            assert_eq!(unmap_answer("rank4", &json!({"choice": shown}), &p), json!({"choice": 2}));
        }
    }

    #[test]
    fn multilabel_unpermuted() {
        assert!(perm("multilabel", 1, 1).is_none());
    }
}

//! `hfl-api stats`: agreement and annotator-quality report.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use serde_json::Value;

use crate::db;

/// Krippendorff's alpha for nominal data. Each unit is the list of values different annotators
/// gave it. Units with fewer than 2 values are ignored. `None` if there's no variation to
/// measure against (e.g. everyone always said the same thing).
pub fn alpha(units: &[Vec<String>]) -> Option<f64> {
    let mut o: HashMap<(&str, &str), f64> = HashMap::new();
    for u in units.iter().filter(|u| u.len() >= 2) {
        let w = 1.0 / (u.len() - 1) as f64;
        for (i, c) in u.iter().enumerate() {
            for (j, k) in u.iter().enumerate() {
                if i != j {
                    *o.entry((c, k)).or_default() += w;
                }
            }
        }
    }
    let n: f64 = o.values().sum();
    let mut nc: HashMap<&str, f64> = HashMap::new();
    for (&(c, _), &v) in &o {
        *nc.entry(c).or_default() += v;
    }
    let observed: f64 = o.iter().filter(|((c, k), _)| c != k).map(|(_, v)| v).sum();
    let mut expected = 0.0;
    for (c, a) in &nc {
        for (k, b) in &nc {
            if c != k {
                expected += a * b;
            }
        }
    }
    (expected > 0.0 && n > 1.0).then(|| 1.0 - (n - 1.0) * observed / expected)
}

/// Fraction of annotator pairs that agree, averaged over units with >= 2 values.
fn pair_agreement(units: &[Vec<String>]) -> Option<f64> {
    let mut sum = 0.0;
    let mut n = 0;
    for u in units.iter().filter(|u| u.len() >= 2) {
        let (mut agree, mut pairs) = (0, 0);
        for i in 0..u.len() {
            for j in i + 1..u.len() {
                pairs += 1;
                agree += usize::from(u[i] == u[j]);
            }
        }
        sum += agree as f64 / pairs as f64;
        n += 1;
    }
    (n > 0).then(|| sum / n as f64)
}

#[derive(Default)]
struct PerKind {
    tasks: std::collections::HashSet<i64>,
    labels: usize,
    skips: usize,
    /// (task, sub-unit) -> values from distinct annotators
    units: HashMap<(i64, String), Vec<String>>,
}

#[derive(Default)]
struct PerUser {
    labels: usize,
    skips: usize,
    latencies: Vec<i64>,
    fast: usize,
    /// (agreeing, comparisons) against other annotators on shared units
    agree: (usize, usize),
    gold: (usize, usize),
}

fn pct(x: Option<f64>) -> String {
    x.map_or("n/a".into(), |x| format!("{:.1}%", 100.0 * x))
}

pub fn run(db_path: &str, fast_ms: i64) -> Result<()> {
    let c = db::open(db_path)?;
    let mut st = c.prepare(
        "SELECT l.task_id, t.kind, u.sub, l.answer, l.latency_ms, t.gold
         FROM labels l JOIN tasks t ON t.id = l.task_id JOIN users u ON u.id = l.user_id",
    )?;
    let mut kinds: BTreeMap<String, PerKind> = BTreeMap::new();
    let mut users: BTreeMap<String, PerUser> = BTreeMap::new();
    // (unit, annotator, value) for the per-annotator agreement pass below
    let mut obs: Vec<(String, (i64, String), String, String)> = Vec::new();

    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let (task, kind, sub): (i64, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let answer: Value = serde_json::from_str(&r.get::<_, String>(3)?)?;
        let latency: Option<i64> = r.get(4)?;
        let gold: Option<Value> = r.get::<_, Option<String>>(5)?.map(|g| serde_json::from_str(&g)).transpose()?;
        let k = kinds.entry(kind.clone()).or_default();
        let u = users.entry(sub.clone()).or_default();
        k.tasks.insert(task);
        if answer["skip"] == Value::Bool(true) {
            k.skips += 1;
            u.skips += 1;
            continue;
        }
        k.labels += 1;
        u.labels += 1;
        if let Some(l) = latency {
            u.latencies.push(l);
            u.fast += usize::from(l < fast_ms);
        }
        if let Some(g) = gold {
            u.gold.1 += 1;
            u.gold.0 += usize::from(g == answer);
        }
        let mut add = |sub_unit: String, value: String| {
            k.units.entry((task, sub_unit.clone())).or_default().push(value.clone());
            obs.push((kind.clone(), (task, sub_unit), sub.clone(), value));
        };
        if kind == "multilabel" {
            for (q, v) in answer["answers"].as_object().into_iter().flatten() {
                add(q.clone(), v.to_string());
            }
        } else {
            add(String::new(), answer["choice"].to_string());
        }
    }

    // Per-annotator agreement with everyone else on the same unit.
    let mut by_unit: HashMap<(&str, &(i64, String)), Vec<(&str, &str)>> = HashMap::new();
    for (kind, unit, sub, val) in &obs {
        by_unit.entry((kind, unit)).or_default().push((sub, val));
    }
    for vals in by_unit.values().filter(|v| v.len() >= 2) {
        for (i, (sub, val)) in vals.iter().enumerate() {
            let u = users.get_mut(*sub).unwrap();
            for (j, (_, other)) in vals.iter().enumerate() {
                if i != j {
                    u.agree.1 += 1;
                    u.agree.0 += usize::from(val == other);
                }
            }
        }
    }

    println!("== per kind (agreement over units with >= 2 labelers; multilabel units are task x quality) ==");
    println!("{:<16} {:>6} {:>7} {:>6} {:>8} {:>9} {:>8}", "kind", "tasks", "labels", "skips", "overlap", "agree", "alpha");
    for (kind, k) in &kinds {
        let units: Vec<Vec<String>> = k.units.values().cloned().collect();
        let overlap = units.iter().filter(|u| u.len() >= 2).count();
        println!(
            "{:<16} {:>6} {:>7} {:>6} {:>8} {:>9} {:>8}",
            kind,
            k.tasks.len(),
            k.labels,
            k.skips,
            overlap,
            pct(pair_agreement(&units)),
            alpha(&units).map_or("n/a".into(), |a| format!("{a:.3}")),
        );
    }

    println!("\n== per annotator (fast = under {fast_ms} ms) ==");
    println!(
        "{:<24} {:>6} {:>6} {:>10} {:>7} {:>11} {:>12}",
        "annotator", "labels", "skips", "median ms", "fast", "vs others", "gold"
    );
    for (sub, u) in &mut users {
        u.latencies.sort_unstable();
        let median = u.latencies.get(u.latencies.len() / 2).map_or("-".into(), |m| m.to_string());
        let gold = if u.gold.1 == 0 { "-".into() } else { format!("{}/{}", u.gold.0, u.gold.1) };
        println!(
            "{:<24} {:>6} {:>6} {:>10} {:>7} {:>11} {:>12}",
            sub,
            u.labels,
            u.skips,
            median,
            pct((u.labels > 0).then(|| u.fast as f64 / u.labels as f64)),
            pct((u.agree.1 > 0).then(|| u.agree.0 as f64 / u.agree.1 as f64)),
            gold,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(v: &[&[&str]]) -> Vec<Vec<String>> {
        v.iter().map(|u| u.iter().map(|s| s.to_string()).collect()).collect()
    }

    #[test]
    fn perfect_agreement() {
        let u = units(&[&["x", "x"], &["y", "y"], &["x", "x", "x"], &["y", "y"]]);
        assert!((alpha(&u).unwrap() - 1.0).abs() < 1e-9);
        assert_eq!(pair_agreement(&u), Some(1.0));
    }

    #[test]
    fn no_variation_is_undefined() {
        assert_eq!(alpha(&units(&[&["x", "x"], &["x", "x"]])), None);
    }

    // Worked example from Krippendorff's nominal-data formulation: two coders, 12 units.
    #[test]
    fn two_coders_known_value() {
        let u = units(&[
            &["a", "a"], &["b", "b"], &["b", "b"], &["a", "a"], &["a", "a"], &["a", "a"],
            &["b", "b"], &["a", "b"], &["a", "a"], &["b", "a"], &["b", "b"], &["a", "a"],
        ]);
        // n=24, a: 14 slots, b: 10 slots -> expected = 2*14*10 = 280, observed = 4
        let want = 1.0 - 23.0 * 4.0 / 280.0;
        assert!((alpha(&u).unwrap() - want).abs() < 1e-9, "{:?} vs {want}", alpha(&u));
    }
}

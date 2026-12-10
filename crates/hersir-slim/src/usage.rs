//! Time spent and tokens used, per project and per role. Sub-agents are counted apart from the coordinator that
//! started them.
use rusqlite::params;
use serde_json::{json, Value};

use crate::db::Db;
use crate::paths::now_ms;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub project: String,
    /// chief | coordinator | sub-agents | tester | pentester
    pub role: String,
    pub runs: i64,
    pub minutes: i64,
    pub input: i64,
    pub output: i64,
    pub cached: i64,
    pub cost: Option<f64>,
    pub measured: bool,
}

pub fn rows(db: &Db, from: i64, to: i64) -> Vec<Row> {
    struct Raw { project: String, role: String, runs: i64, ms: i64, input: i64, output: i64, cached: i64, sub_in: i64, sub_out: i64, sub_cached: i64, subs: i64, cost: Option<f64>, measured: i64 }
    let raw = db.all(
        "SELECT COALESCE(p.name, 'General'), r.role, count(*), sum(COALESCE(r.ended_at, ?3) - r.started_at),
                sum(r.input_tokens), sum(r.output_tokens), sum(r.cached_tokens),
                sum(r.sub_input_tokens), sum(r.sub_output_tokens), sum(r.sub_cached_tokens), sum(r.sub_agents),
                sum(r.cost_usd), min(r.measured)
         FROM runs r LEFT JOIN projects p ON p.id = r.project_id
         WHERE r.started_at >= ?1 AND r.started_at < ?2
         GROUP BY 1, 2 ORDER BY (p.name IS NULL), 1 COLLATE NOCASE,
           CASE r.role WHEN 'chief' THEN 0 WHEN 'coordinator' THEN 1 WHEN 'tester' THEN 3 ELSE 4 END",
        params![from, to, now_ms()],
        |r| Ok(Raw { project: r.get(0)?, role: r.get(1)?, runs: r.get(2)?, ms: r.get(3)?, input: r.get(4)?, output: r.get(5)?, cached: r.get(6)?,
                     sub_in: r.get(7)?, sub_out: r.get(8)?, sub_cached: r.get(9)?, subs: r.get(10)?, cost: r.get(11)?, measured: r.get(12)? }),
    );
    let mut out = Vec::new();
    for r in raw {
        let minutes = (r.ms as f64 / 60_000.0).round() as i64;
        out.push(Row { project: r.project.clone(), role: r.role.clone(), runs: r.runs, minutes, input: r.input, output: r.output, cached: r.cached, cost: r.cost, measured: r.measured != 0 });
        if r.sub_in + r.sub_out + r.sub_cached > 0 || r.subs > 0 {
            // Their time is inside the session that started them, and their cost is in its cost.
            out.push(Row { project: r.project, role: "sub-agents".into(), runs: r.subs, minutes: 0, input: r.sub_in, output: r.sub_out, cached: r.sub_cached, cost: None, measured: r.measured != 0 });
        }
    }
    out
}

pub fn report(db: &Db, from: i64, to: i64) -> Value {
    let rows = rows(db, from, to);
    let mut t = Row::default();
    let mut any_cost = false;
    for r in &rows {
        if r.role != "sub-agents" {
            t.runs += r.runs;
        }
        t.minutes += r.minutes;
        t.input += r.input;
        t.output += r.output;
        t.cached += r.cached;
        if let Some(c) = r.cost {
            any_cost = true;
            t.cost = Some(t.cost.unwrap_or(0.0) + c);
        }
    }
    let round = |c: Option<f64>| c.map(|c| (c * 100.0).round() / 100.0);
    json!({
        "rows": rows.iter().map(|r| json!({ "project": r.project, "role": r.role, "runs": r.runs,
            "minutes": if r.role == "sub-agents" { Value::Null } else { json!(r.minutes) }, "input": r.input,
            "output": r.output, "cached": r.cached, "cost": round(r.cost), "measured": r.measured })).collect::<Vec<_>>(),
        "totals": { "runs": t.runs, "minutes": t.minutes, "input": t.input, "output": t.output, "cached": t.cached,
                    "cost": if any_cost { round(t.cost) } else { None } },
    })
}

fn count(n: i64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        n if n >= 1_000 => format!("{:.0}k", n as f64 / 1e3),
        n => n.to_string(),
    }
}

/// The same as text, for the Chief.
pub fn text(db: &Db, days: i64) -> String {
    let to = now_ms() + 1;
    let from = if days <= 0 { 0 } else { to - days * 86_400_000 };
    let rows = rows(db, from, to);
    if rows.is_empty() {
        return "Nothing has run in that period.".into();
    }
    let mut out = format!("Usage over {}:\n", if days <= 0 { "all time".to_string() } else { format!("the last {days} days") });
    for r in rows {
        if r.role == "sub-agents" {
            out.push_str(&format!(
                "- {} · sub-agents: {} started, {} tokens in ({} of them from the cache), {} out (their time and cost are part of the line above)\n",
                r.project, r.runs, count(r.input), count(r.cached), count(r.output)
            ));
            continue;
        }
        out.push_str(&format!(
            "- {} · {}: {} runs, {} min, {} tokens in ({} of them from the cache), {} out{}{}\n",
            r.project, r.role, r.runs, r.minutes, count(r.input), count(r.cached), count(r.output),
            r.cost.map(|c| format!(", ${c:.2}")).unwrap_or_default(),
            if r.measured { "" } else { " (not fully measured)" }
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_per_project_and_role_and_splits_sub_agents() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("t.db")).unwrap();
        db.exec("INSERT INTO projects(id, name, folder, created_at) VALUES (1, 'shop-web', '/x', 0)", []);
        let run = |role: &str, project: Option<i64>, start: i64, mins: i64, input: i64, sub: i64, cost: Option<f64>, measured: bool| {
            db.exec("INSERT INTO runs(role, project_id, provider, started_at, ended_at, input_tokens, output_tokens, cached_tokens, sub_input_tokens, sub_agents, cost_usd, measured)
                     VALUES (?1, ?2, 'claude', ?3, ?4, ?5, 10, 100, ?6, ?7, ?8, ?9)",
                params![role, project, start, start + mins * 60_000, input, sub, (sub > 0) as i64 * 2, cost, measured]);
        };
        run("chief", None, 1000, 2, 50, 0, Some(0.10), true);
        run("coordinator", Some(1), 2000, 10, 500, 300, Some(1.0), true);
        run("coordinator", Some(1), 3000, 5, 100, 0, Some(0.5), true);
        run("tester", Some(1), 4000, 3, 70, 0, None, false);
        run("coordinator", Some(1), 9_000_000_000, 5, 1, 0, None, true); // outside the period
        let rows = rows(&db, 0, 1_000_000);
        let got: Vec<(&str, &str, i64, i64, i64)> = rows.iter().map(|r| (r.project.as_str(), r.role.as_str(), r.runs, r.minutes, r.input)).collect();
        assert_eq!(got, vec![
            ("shop-web", "coordinator", 2, 15, 600),
            ("shop-web", "sub-agents", 2, 0, 300),
            ("shop-web", "tester", 1, 3, 70),
            ("General", "chief", 1, 2, 50),
        ]);
        assert!(!rows[2].measured && rows[0].measured);
        let rep = report(&db, 0, 1_000_000);
        assert_eq!(rep["totals"]["runs"], 4);
        assert_eq!(rep["totals"]["input"], 1020);
        assert_eq!(rep["totals"]["cost"], 1.6);
        assert!(text(&db, 0).contains("shop-web · sub-agents"));
    }
}

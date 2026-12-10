//! The two blocks sessions end their answers with: a coordinator's `<hersir-result>` and a checker's
//! `<hersir-check>`. Both are `key: value` lines; a value runs on until the next key.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Finished,
    Question,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobResult {
    pub status: Option<Status>,
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub pr: Option<String>,
    pub summary: String,
    pub question: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub pass: bool,
    pub findings: String,
}

/// The inside of the last `<tag>…</tag>` in `text`.
fn inside<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.rfind(&open)? + open.len();
    let rest = &text[start..];
    Some(rest.find(&close).map(|end| &rest[..end]).unwrap_or(rest))
}

/// The block's fields. A line starts a field when it begins with one of `keys` that hasn't started yet and, for a
/// field with fixed answers, carries one of them (`fits`). Every other line is text of the field before it: a
/// summary that says "Status: all tests pass" stays a summary.
fn fields(body: &str, keys: &[&str], fits: impl Fn(&str, &str) -> bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        let key = trimmed.split_once(':').map(|(k, v)| (k.trim().trim_start_matches(['-', '*', ' ']).trim_matches('*').to_ascii_lowercase(), v.trim()));
        match key {
            Some((k, v)) if keys.contains(&k.as_str()) && !out.iter().any(|(seen, _)| *seen == k) && fits(&k, v) => out.push((k, v.to_string())),
            _ => {
                if let Some((_, v)) = out.last_mut() {
                    if !v.is_empty() {
                        v.push('\n');
                    }
                    v.push_str(trimmed);
                }
            }
        }
    }
    for (_, v) in &mut out {
        *v = v.trim().to_string();
    }
    out
}

/// A fixed answer as written: lower case, without the code marks or stars a model may put around it.
fn word(v: &str) -> String {
    v.trim().trim_matches(['`', '*']).trim().to_ascii_lowercase()
}

fn filled(v: &str) -> Option<String> {
    let v = v.trim().trim_matches('`').trim();
    let empty = v.is_empty() || v.starts_with('<') || matches!(v.to_ascii_lowercase().as_str(), "none" | "n/a" | "-" | "null");
    (!empty).then(|| v.to_string())
}

pub fn result(text: &str) -> Option<JobResult> {
    let body = inside(text, "hersir-result")?;
    let mut r = JobResult::default();
    let fits = |k: &str, v: &str| k != "status" || matches!(word(v).as_str(), "finished" | "question" | "failed");
    for (k, v) in fields(body, &["status", "branch", "commit", "pr", "summary", "question"], fits) {
        match k.as_str() {
            "status" => {
                r.status = match word(&v).as_str() {
                    "finished" => Some(Status::Finished),
                    "question" => Some(Status::Question),
                    "failed" => Some(Status::Failed),
                    _ => None,
                }
            }
            "branch" => r.branch = filled(&v),
            "commit" => {
                r.commit = filled(&v).and_then(|c| c.split_whitespace().next().map(|t| t.trim_matches(['`', ',', '.']).to_string())).filter(|c| !c.is_empty())
            }
            "pr" => r.pr = filled(&v),
            "summary" => r.summary = v,
            "question" => r.question = filled(&v).unwrap_or_default(),
            _ => {}
        }
    }
    r.status?;
    Some(r)
}

pub fn check(text: &str) -> Option<Check> {
    let body = inside(text, "hersir-check")?;
    let mut pass = None;
    let mut findings = String::new();
    let fits = |k: &str, v: &str| k != "verdict" || matches!(word(v).as_str(), "pass" | "fail");
    for (k, v) in fields(body, &["verdict", "findings"], fits) {
        match k.as_str() {
            "verdict" => {
                pass = match word(&v).as_str() {
                    "pass" => Some(true),
                    "fail" => Some(false),
                    _ => None,
                }
            }
            "findings" => findings = filled(&v).unwrap_or_default(),
            _ => {}
        }
    }
    Some(Check { pass: pass?, findings })
}

/// The text without its blocks, for showing to people.
pub fn without_blocks(text: &str) -> String {
    let mut t = text.to_string();
    for tag in ["hersir-result", "hersir-check"] {
        while let Some(start) = t.find(&format!("<{tag}>")) {
            let end = t[start..].find(&format!("</{tag}>")).map(|e| start + e + tag.len() + 3).unwrap_or(t.len());
            t.replace_range(start..end, "");
        }
    }
    t.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_result() {
        let t = "Done.\n\n<hersir-result>\nstatus: finished\nbranch: hersir/dark-mode\ncommit: `abc123def` (HEAD)\npr: <pull request address, once there is one>\nsummary: Added the switch.\nChecked: npm test passes.\nquestion:\n</hersir-result>\n";
        let r = result(t).unwrap();
        assert_eq!(r.status, Some(Status::Finished));
        assert_eq!((r.branch.as_deref(), r.commit.as_deref(), r.pr), (Some("hersir/dark-mode"), Some("abc123def"), None));
        assert_eq!(r.summary, "Added the switch.\nChecked: npm test passes.");
        assert_eq!(r.question, "");
        assert_eq!(without_blocks(t), "Done.");
    }

    #[test]
    fn a_question_and_what_is_not_a_result() {
        let r = result("<hersir-result>\nstatus: question\nquestion: Which colour?\n1. blue\n2. green\n</hersir-result>").unwrap();
        assert_eq!((r.status, r.question.as_str()), (Some(Status::Question), "Which colour?\n1. blue\n2. green"));
        assert_eq!(result("no block here"), None);
        assert_eq!(result("<hersir-result>\nstatus: finished | question | failed\n</hersir-result>"), None);
        // the last block counts, and a missing end tag is forgiven
        let r = result("<hersir-result>\nstatus: failed\n</hersir-result> later <hersir-result>\nstatus: finished\ncommit: aa11").unwrap();
        assert_eq!((r.status, r.commit.as_deref()), (Some(Status::Finished), Some("aa11")));
    }

    #[test]
    fn a_check() {
        let c = check("<hersir-check>\nverdict: fail\nfindings:\n1. The test `a` fails.\n2. No dark mode on /login.\n</hersir-check>").unwrap();
        assert!(!c.pass);
        assert_eq!(c.findings, "1. The test `a` fails.\n2. No dark mode on /login.");
        assert_eq!(check("<hersir-check>\nverdict: pass\nfindings: none\n</hersir-check>"), Some(Check { pass: true, findings: String::new() }));
        assert_eq!(check("<hersir-check>\nverdict: maybe\n</hersir-check>"), None);
    }

    #[test]
    fn a_line_inside_the_text_doesnt_rewrite_the_block() {
        let r = result("<hersir-result>\nstatus: finished\nbranch: hersir/x\ncommit: abc1234\npr:\nsummary: Added the importer.\n- **Status**: all tests pass\nStatus: green, nothing left\nCommit: see above\nquestion:\n</hersir-result>").unwrap();
        assert_eq!(r.status, Some(Status::Finished));
        assert_eq!(r.commit.as_deref(), Some("abc1234"));
        assert!(r.summary.contains("all tests pass") && r.summary.contains("Status: green") && r.summary.contains("Commit: see above"), "{}", r.summary);
        // Also when the text comes first.
        let r = result("<hersir-result>\nsummary: Status: green.\nstatus: `finished`\ncommit: abc1234\n</hersir-result>").unwrap();
        assert_eq!(r.status, Some(Status::Finished));
        let c = check("<hersir-check>\nverdict: pass\nfindings:\nVerdict: fail would be too strong for the missing test.\n</hersir-check>").unwrap();
        assert!(c.pass && c.findings.contains("too strong"));
        assert!(result("<hersir-result>\nstatus: done\n</hersir-result>").is_none());
    }
}

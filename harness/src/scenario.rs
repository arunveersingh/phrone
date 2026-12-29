//! L6 scenarios: parse `tests/scenarios/*.scenario`, bind steps, run them (T3).
//!
//! File format (specs/T3/requirements.md R2):
//! ```text
//! Scenario: S<n> <title>
//! Serves: <decisions / invariants>
//! Status: active | pending(<reason>)
//! Given … / When … / Then … / And …
//! ```
//! Blank lines and `#` comments are allowed anywhere.

use std::fs;
use std::path::Path;

/// The approved scenario ids (harness §7): exactly S1..=S22.
pub const APPROVED_IDS: std::ops::RangeInclusive<u8> = 1..=22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyword {
    Given,
    When,
    Then,
    And,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Active,
    Pending(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub keyword: Keyword,
    pub text: String,
    /// 1-based line number in the file.
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    pub id: u8,
    pub title: String,
    pub serves: String,
    pub status: Status,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// 1-based line number the error refers to.
    pub line: usize,
    pub message: String,
}

fn perr<T>(line: usize, message: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError {
        line,
        message: message.into(),
    })
}

/// `S06-slug.scenario` → `Some(6)`. Exactly two digits, then `-`, then a
/// non-empty slug of `[a-z0-9-]`.
fn id_from_file_name(file_name: &str) -> Option<u8> {
    let stem = file_name.strip_prefix('S')?.strip_suffix(".scenario")?;
    let (digits, slug) = (stem.get(..2)?, stem.get(2..)?);
    let slug = slug.strip_prefix('-')?;
    let slug_ok = !slug.is_empty()
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !digits.chars().all(|c| c.is_ascii_digit()) || !slug_ok {
        return None;
    }
    digits.parse().ok()
}

fn keyword(line: &str) -> Option<(Keyword, &str)> {
    for (word, kw) in [
        ("Given", Keyword::Given),
        ("When", Keyword::When),
        ("Then", Keyword::Then),
        ("And", Keyword::And),
    ] {
        if let Some(rest) = line.strip_prefix(word)
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            return Some((kw, rest.trim()));
        }
    }
    None
}

/// Parse one scenario file. `file_name` must carry the same id (`S06-…` ↔ `Scenario: S6`).
pub fn parse(file_name: &str, text: &str) -> Result<Scenario, ParseError> {
    let mut header_id: Option<(u8, String, usize)> = None;
    let mut serves: Option<String> = None;
    let mut status: Option<Status> = None;
    let mut steps: Vec<Step> = Vec::new();
    let mut seen_when = false;
    // A `When` (and its `And`s) must be followed by a `Then` (review A5).
    let mut when_open = false;
    let mut prev: Option<Keyword> = None;
    let mut last_line = 0;

    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        last_line = n;
        if raw.chars().any(|c| c.is_control() && c != '\t') {
            return perr(n, "control character in line");
        }
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(v) = line.strip_prefix("Scenario:") {
            if !steps.is_empty() || header_id.is_some() {
                return perr(n, "`Scenario:` must appear once, before any step");
            }
            let v = v.trim();
            let Some(rest) = v.strip_prefix('S') else {
                return perr(n, "expected `Scenario: S<n> <title>`");
            };
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            let Ok(id) = digits.parse::<u8>() else {
                return perr(n, "expected `Scenario: S<n> <title>`");
            };
            let after = &rest[digits.len()..];
            if !after.starts_with(char::is_whitespace) {
                return perr(n, "expected whitespace between the id and the title");
            }
            let title = after.trim().to_string();
            if title.is_empty() {
                return perr(n, "scenario title is empty");
            }
            header_id = Some((id, title, n));
            continue;
        }
        if let Some(v) = line.strip_prefix("Serves:") {
            if !steps.is_empty() || serves.is_some() {
                return perr(n, "`Serves:` must appear once, before any step");
            }
            let v = v.trim();
            if v.is_empty() {
                return perr(n, "`Serves:` is empty");
            }
            serves = Some(v.to_string());
            continue;
        }
        if let Some(v) = line.strip_prefix("Status:") {
            if !steps.is_empty() || status.is_some() {
                return perr(n, "`Status:` must appear once, before any step");
            }
            let v = v.trim();
            status = Some(if v == "active" {
                Status::Active
            } else if let Some(r) = v.strip_prefix("pending(").and_then(|r| r.strip_suffix(')'))
                && !r.trim().is_empty()
                && !r.contains(['(', ')'])
            {
                Status::Pending(r.trim().to_string())
            } else {
                return perr(
                    n,
                    "expected `Status: active` or `Status: pending(<reason>)`",
                );
            });
            continue;
        }
        let Some((kw, rest)) = keyword(line) else {
            return perr(
                n,
                format!("unknown line (expected Given/When/Then/And): {line}"),
            );
        };
        if steps.is_empty() {
            // First step: the header must be complete.
            if header_id.is_none() {
                return perr(n, "missing `Scenario:` header before the first step");
            }
            if serves.is_none() {
                return perr(n, "missing `Serves:` header before the first step");
            }
            if status.is_none() {
                return perr(n, "missing `Status:` header before the first step");
            }
        }
        if rest.is_empty() {
            return perr(n, "step has no text");
        }
        match kw {
            Keyword::When => {
                seen_when = true;
                when_open = true;
            }
            Keyword::Then if !seen_when => return perr(n, "`Then` before any `When`"),
            Keyword::Then => when_open = false,
            Keyword::Given if when_open => {
                return perr(n, "`Given` after a `When` that has no `Then`");
            }
            Keyword::Given => {
                // A Given after a Then starts a new case: the next Then needs its own When.
                if prev == Some(Keyword::Then) {
                    seen_when = false;
                }
            }
            Keyword::And => {}
        }
        if kw != Keyword::And {
            prev = Some(kw);
        }
        steps.push(Step {
            keyword: kw,
            text: rest.to_string(),
            line: n,
        });
    }

    let Some((id, title, id_line)) = header_id else {
        return perr(last_line.max(1), "missing `Scenario:` header");
    };
    if id_from_file_name(file_name) != Some(id) {
        return perr(
            id_line,
            format!("scenario id S{id} does not match file name {file_name}"),
        );
    }
    let (Some(serves), Some(status)) = (serves, status) else {
        return perr(last_line.max(1), "missing `Serves:` or `Status:` header");
    };
    if when_open {
        return perr(last_line.max(1), "the last `When` has no `Then` after it");
    }
    if !steps.iter().any(|s| s.keyword == Keyword::Then) {
        return perr(last_line.max(1), "scenario has no `Then` step");
    }
    Ok(Scenario {
        id,
        title,
        serves,
        status,
        steps,
    })
}

/// R7: the ids must be exactly the approved set, each once.
/// specs/T9d R4 (decision 072): the scenario ids named in
/// `PHRONE_SKIP_SCENARIOS` (`S13 S15`). Tokens that are not `S<n>` with
/// `n` in 1..=255 are ignored, so they never skip anything by accident.
pub fn skipped_ids(var: Option<&str>) -> std::collections::BTreeSet<u8> {
    var.unwrap_or("")
        .split_whitespace()
        .filter_map(|t| t.strip_prefix('S'))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|n| n.parse::<u8>().ok())
        .filter(|&n| n > 0)
        .collect()
}

/// T9d review L1: `skipped_ids` of the list, but only inside CI
/// (`nested` is `PHRONE_CI_NESTED`, which ci.sh exports as `1` to its
/// children) or when asked (`load` is `PHRONE_SKIP_LOAD_SENSITIVE`, `1`).
pub fn skipped_in(
    list: Option<&str>,
    nested: Option<&str>,
    load: Option<&str>,
) -> std::collections::BTreeSet<u8> {
    if nested == Some("1") || load == Some("1") {
        skipped_ids(list)
    } else {
        std::collections::BTreeSet::new()
    }
}

pub fn check_ids(ids: &[u8]) -> Result<(), String> {
    let mut sorted = ids.to_vec();
    sorted.sort_unstable();
    if let Some(w) = sorted.windows(2).find(|w| w[0] == w[1]) {
        return Err(format!("duplicate scenario id S{}", w[0]));
    }
    let want: Vec<u8> = APPROVED_IDS.collect();
    if sorted != want {
        let missing: Vec<String> = want
            .iter()
            .filter(|i| !sorted.contains(i))
            .map(|i| format!("S{i}"))
            .collect();
        let extra: Vec<String> = sorted
            .iter()
            .filter(|i| !want.contains(i))
            .map(|i| format!("S{i}"))
            .collect();
        return Err(format!(
            "expected exactly S1..S22; missing [{}], unexpected [{}]",
            missing.join(", "),
            extra.join(", ")
        ));
    }
    Ok(())
}

/// Load every `*.scenario` regular file in `dir`, sorted by file name.
/// An unreadable directory yields an empty list (the caller's id check then fails).
pub fn load_dir(dir: impl AsRef<Path>) -> Vec<(String, Result<Scenario, ParseError>)> {
    let Ok(entries) = fs::read_dir(dir.as_ref()) else {
        return Vec::new();
    };
    let mut files: Vec<(String, std::path::PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.ends_with(".scenario").then(|| (name, e.path()))
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|(name, path)| {
            let parsed = match fs::read_to_string(&path) {
                Ok(text) => parse(&name, &text),
                Err(e) => perr(1, format!("cannot read file: {e}")),
            };
            (name, parsed)
        })
        .collect()
}

/// Shared state for step definitions within one scenario run. Later work
/// packages add fields (daemon handle, fake hosts, …).
#[derive(Debug, Default)]
pub struct World {
    /// Free-form notes for step definitions (e.g. what was set up).
    pub log: Vec<String>,
    /// The real core (C3): a ledger over a temporary store.
    pub core: Option<crate::core_sut::CoreSut>,
    /// Object ids by the names the steps give them ("candidate", "question").
    pub names: std::collections::BTreeMap<String, String>,
    /// The shim, the spool and the real daemon (specs/D2 R13, R14).
    pub hooks: Option<crate::steps::Hooks>,
    /// The daemon and the rules for S8, S9, S19 (specs/E1a R23).
    pub extract: Option<crate::extract_steps::ExtractWorld>,
    /// The daemon and the owner route for S14 (specs/R1a R21).
    pub review: Option<crate::review_steps::ReviewWorld>,
}

pub type StepFn = fn(&mut World, &str) -> Result<(), String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Pending(String),
    Fail(String),
}

/// Step definitions, bound by exact, case-sensitive prefix of the step text.
/// When several prefixes match, the longest wins.
#[derive(Debug, Default)]
pub struct Registry {
    steps: Vec<(String, StepFn)>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bind `prefix` to `f`. Panics on an empty or duplicate prefix: both
    /// are programming errors that would silently bind the wrong steps.
    pub fn register(&mut self, prefix: &str, f: StepFn) {
        assert!(!prefix.trim().is_empty(), "empty step prefix");
        assert!(
            !self.steps.iter().any(|(p, _)| p == prefix),
            "duplicate step prefix: {prefix}"
        );
        self.steps.push((prefix.to_string(), f));
    }

    fn lookup(&self, text: &str) -> Option<StepFn> {
        self.steps
            .iter()
            .filter(|(p, _)| {
                // Whole-word match: the prefix ends the text or is followed by whitespace.
                text.strip_prefix(p.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
            })
            .max_by_key(|(p, _)| p.len())
            .map(|(_, f)| *f)
    }

    /// Run a scenario. Pending scenarios are not executed (R4); an unbound
    /// step fails (R5); steps after the first failure are not run.
    pub fn run(&self, scenario: &Scenario) -> Outcome {
        if let Status::Pending(reason) = &scenario.status {
            return Outcome::Pending(reason.clone());
        }
        let mut world = World::default();
        let mut after_then = false;
        for step in &scenario.steps {
            // A Given after a Then starts a new case with fresh state (review B3).
            match step.keyword {
                Keyword::Given if after_then => {
                    world = World::default();
                    after_then = false;
                }
                Keyword::Then => after_then = true,
                _ => {}
            }
            let Some(f) = self.lookup(&step.text) else {
                return Outcome::Fail(format!(
                    "line {}: no step definition for: {}",
                    step.line, step.text
                ));
            };
            if let Err(why) = f(&mut world, &step.text) {
                return Outcome::Fail(format!(
                    "line {}: step `{}` failed: {why}",
                    step.line, step.text
                ));
            }
        }
        Outcome::Pass
    }
}

#[cfg(test)]
mod t9d_tests {
    use super::skipped_ids;

    /// specs/T9d R4: no variable, nothing skipped.
    #[test]
    fn t9d_r4_no_variable_skips_nothing() {
        assert!(skipped_ids(None).is_empty());
        assert!(skipped_ids(Some("")).is_empty());
    }

    /// specs/T9d R4: `S13 S15` → {13, 15}; spacing does not matter.
    #[test]
    fn t9d_r4_ids_are_parsed() {
        let s = skipped_ids(Some("S13 S15"));
        assert_eq!(s.into_iter().collect::<Vec<_>>(), vec![13, 15]);
        let s = skipped_ids(Some("  S1\tS22  "));
        assert_eq!(s.into_iter().collect::<Vec<_>>(), vec![1, 22]);
    }

    /// T9d review L1: the list counts only inside CI (`PHRONE_CI_NESTED=1`,
    /// which ci.sh exports to its children) or with
    /// `PHRONE_SKIP_LOAD_SENSITIVE=1`; a stray export in a shell skips
    /// nothing in a plain `cargo test` or `cargo mutants` run.
    #[test]
    fn t9d_l1_list_counts_only_inside_ci() {
        use super::skipped_in;
        assert!(skipped_in(Some("S13"), None, None).is_empty());
        assert!(skipped_in(Some("S13"), Some("yes"), Some("0")).is_empty());
        let in_ci = skipped_in(Some("S13"), Some("1"), None);
        assert_eq!(in_ci.into_iter().collect::<Vec<_>>(), vec![13]);
        let asked = skipped_in(Some("S13"), None, Some("1"));
        assert_eq!(asked.into_iter().collect::<Vec<_>>(), vec![13]);
    }

    /// specs/T9d R4: tokens that are not `S<n>` are ignored, never skip
    /// anything by accident.
    #[test]
    fn t9d_r4_junk_is_ignored() {
        let s = skipped_ids(Some("13 s14 S S1x S300 S-1 S15"));
        assert_eq!(s.into_iter().collect::<Vec<_>>(), vec![15]);
    }
}

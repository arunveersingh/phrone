//! specs/E1b R17, R18 (decision 071 §7, §8; harness §5): local mode's
//! evals. An owner-run test records `evals/cassettes/local-<model>-G1.json`
//! and `-G2.json` with a real local model over the private G1 and G2
//! transcripts; a CI test scores every committed `local-*` cassette
//! against `evals/thresholds.toml` and prints the result without failing
//! on the bars (071 §7: they gate after the owner reviews the first
//! recording), passes when there is none, and fails on a cassette that
//! does not parse. CI never runs a model and never reaches beyond loopback
//! (R17): the CI tests here use an in-process stub `Provider`, no socket.
//!
//! Written by the test author from the spec only, before the
//! implementation.
//!
//! Names the implementer must follow (all in `phrone_harness::eval`):
//! - `fn local_cassette_name(model: &str, set: &str) -> String`: the file
//!   name `local-<model>-<set>.json`, where every character of `model`
//!   outside `[A-Za-z0-9._-]` becomes `_` (model names hold `:` and `/`,
//!   R1), e.g. `("qwen2.5:7b-instruct", "G1")` →
//!   `local-qwen2.5_7b-instruct-G1.json`.
//! - `fn local_cassette(set: &str, transcript: &[Turn], model: &str,
//!   provider: &dyn phrone_core::provider::Provider) -> Result<String,
//!   String>`: local mode's output on a transcript as a T6 cassette, the
//!   file's text. As `none_cassette`: owner turns `human_observed`, every
//!   turn at one fixed time and `now` 30 minutes later (every session
//!   ended), the rules first; then each window's prompt goes to
//!   `provider`, and its answer is parsed and checked (R9, R14). The
//!   cassette's `extractor` contains `local-v1`; its owner-approved items
//!   (rules and model) are the items, each with the located owner turn's
//!   text (R13's approval quote) among its `quotes`. A failed call or an
//!   answer that does not parse is `Err` (a recording is whole or not
//!   written).
//! - `struct CassetteScore { pub file: String, pub set: String, pub report:
//!   Report, pub verdicts: BTreeMap<String, Verdict>, pub located: bool }`:
//!   `file` is the file name; `located` says whether the verified private
//!   transcript was there to locate quotes.
//! - `fn score_cassettes(dir: &Path, root: &Path) -> Result<Vec<CassetteScore>,
//!   String>`: every file in `dir` named `local-*.json`, by name (other
//!   files are ignored), parsed with `load_cassette` and scored with
//!   `score` against `root/evals/golden/<set>.json` and `check` against
//!   `root/evals/thresholds.toml`, with the transcript from
//!   `root/.private/eval-inputs/` when present and verified (else none).
//!   A file that does not parse, or whose set has no golden set, is `Err`
//!   naming the file. It never fails on a bar.
//! - The recorder uses `phroned::local::LocalProvider` (exists) on
//!   `127.0.0.1`, port `PHRONE_LOCAL_PORT` (default 11434).

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use phrone_core::provider::{Provider, ProviderError};
use phrone_harness::eval::{
    CassetteScore, Turn, Verdict, load_cassette, load_gold, local_cassette, local_cassette_name,
    parse_thresholds, parse_transcript, score_cassettes, verify_input,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("harness has a parent dir")
        .to_path_buf()
}

/// `(set, private input file)`, as in `eval_none.rs`.
const SETS: [(&str, &str); 2] = [
    ("G1", "session2-conversation.txt"),
    ("G2", "session1-conversation.txt"),
];

/// A fresh, empty directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "phrone-eval-local-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        TempDir(p)
    }
    fn write(&self, name: &str, text: &str) {
        let p = self.0.join(name);
        fs::write(&p, text).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn verdict(v: &Verdict) -> String {
    match v {
        Verdict::Pass => "pass".into(),
        Verdict::Fail { got, bar } => format!("below the bar ({got:.4} vs {bar})"),
        Verdict::NotMeasured => "not measured".into(),
    }
}

fn print_score(s: &CassetteScore) {
    let line = format!(
        "{} ({}): precision {:.4}, recall {:.4}, origin accuracy {:?}, credited {:?}, quotes located: {}",
        s.file,
        s.set,
        s.report.precision,
        s.report.recall,
        s.report.origin_accuracy,
        s.report.assistant_credited_to_owner,
        s.located
    );
    println!("{line}");
    eprintln!("{line}");
    for (k, v) in &s.verdicts {
        println!("  {k}: {} (not gated, 071 §7)", verdict(v));
    }
}

// ---------------------------------------------------------------- names

/// R18: the cassette file name for a model and a set.
#[test]
fn r18_cassette_name() {
    assert_eq!(
        local_cassette_name("qwen2.5:7b-instruct", "G1"),
        "local-qwen2.5_7b-instruct-G1.json"
    );
    assert_eq!(
        local_cassette_name("library/llama3.1:8b", "G2"),
        "local-library_llama3.1_8b-G2.json"
    );
    assert_eq!(local_cassette_name("m", "G1"), "local-m-G1.json");
}

// ---------------------------------------------------------------- the recorder, with a stub

/// A provider in process (no socket, R17) that finds the turn numbers in
/// the prompt and answers one decision citing them; it counts its calls.
struct Stub {
    calls: Cell<usize>,
}

/// The number N of the first `[turn N] <who>:` line whose text starts with
/// `start`.
fn turn_no(prompt: &str, who: &str, start: &str) -> Option<u64> {
    prompt.lines().find_map(|l| {
        let rest = l.strip_prefix("[turn ")?;
        let (n, tail) = rest.split_once("] ")?;
        let text = tail.strip_prefix(who)?.strip_prefix(": ")?;
        text.starts_with(start).then(|| n.parse().ok())?
    })
}

impl Provider for Stub {
    fn complete(&self, prompt: &str) -> Result<String, ProviderError> {
        self.calls.set(self.calls.get() + 1);
        let (Some(p), Some(a)) = (
            turn_no(prompt, "AGENT", "We could keep"),
            turn_no(prompt, "OWNER", "yes, do that"),
        ) else {
            return Ok(r#"{"decisions": []}"#.into());
        };
        Ok(format!(
            "Here you are:\n```json\n{{\"decisions\": [{{\"statement\": \"Keep all session data in one SQLite file with WAL\", \
             \"proposal_turn\": {p}, \"proposal_quote\": \"keep all session data in one SQLite file\", \
             \"approval_turn\": {a}, \"approval_quote\": \"yes, do that\"}}]}}\n```\n"
        ))
    }
}

struct Failing;

impl Provider for Failing {
    fn complete(&self, _prompt: &str) -> Result<String, ProviderError> {
        Err(ProviderError::new("the stub runtime is down"))
    }
}

struct Garbage;

impl Provider for Garbage {
    fn complete(&self, _prompt: &str) -> Result<String, ProviderError> {
        Ok("I cannot help with that.".into())
    }
}

/// A proposal the rules do not see (no R3 marker), approved by the owner.
const SYNTHETIC: &str = "\
### USER
How should we store sessions?
### ASSISTANT
We could keep all session data in one SQLite file with WAL enabled.
### USER
yes, do that
";

/// R18 (the recorder's core, CI): on a synthetic transcript, the model is
/// asked, and the item it found (both quotes located) is in the cassette
/// as owner-approved, with the owner's reply among its quotes; the file is
/// T6's format and names `local-v1`.
#[test]
fn r18_local_cassette_from_a_stub_model() {
    let turns = parse_transcript(SYNTHETIC);
    assert_eq!(turns.len(), 3, "synthetic transcript parses");
    let stub = Stub {
        calls: Cell::new(0),
    };
    let out = local_cassette("SYN", &turns, "stub-model", &stub)
        .unwrap_or_else(|e| panic!("local_cassette: {e}"));
    assert!(stub.calls.get() >= 1, "the model was not asked");
    let c = load_cassette(&out).unwrap_or_else(|e| panic!("T6 format: {e}\n{out}"));
    assert_eq!(c.set, "SYN");
    assert!(
        c.extractor.contains("local-v1"),
        "extractor names local mode: {:?}",
        c.extractor
    );
    assert_eq!(c.items.len(), 1, "{out}");
    let it = &c.items[0];
    assert_eq!(
        it.origin.as_deref(),
        Some("owner_approved_proposal"),
        "{out}"
    );
    assert!(
        it.statement.contains("SQLite"),
        "the model's statement: {:?}",
        it.statement
    );
    assert!(
        it.quotes.iter().any(|q| q == "yes, do that"),
        "the owner's reply is a quote: {:?}",
        it.quotes
    );
    let again = Stub {
        calls: Cell::new(0),
    };
    assert_eq!(
        local_cassette("SYN", &turns, "stub-model", &again).expect("second run"),
        out,
        "the same answers give the same file"
    );
}

/// R18: a recording is whole or not written: a failed call, or an answer
/// that does not parse, is an error.
#[test]
fn r18_local_cassette_fails_on_a_failed_or_bad_answer() {
    let turns = parse_transcript(SYNTHETIC);
    assert!(local_cassette("SYN", &turns, "stub-model", &Failing).is_err());
    assert!(local_cassette("SYN", &turns, "stub-model", &Garbage).is_err());
}

// ---------------------------------------------------------------- the CI report

/// R18 (CI): every committed `local-*` cassette parses and is scored
/// against `evals/thresholds.toml`; the result is printed, never gated
/// (071 §7). With no cassette committed, this passes and says so.
#[test]
fn r18_committed_local_cassettes_are_reported() {
    let root = repo_root();
    // The bars parse (the report reads them).
    let t_text =
        fs::read_to_string(root.join("evals/thresholds.toml")).expect("evals/thresholds.toml");
    let t = parse_thresholds(&t_text).expect("thresholds parse");
    let scores = score_cassettes(&root.join("evals/cassettes"), &root)
        .unwrap_or_else(|e| panic!("a committed local cassette does not parse: {e}"));
    if scores.is_empty() {
        println!("eval_local: no local-* cassette committed yet (R18: the owner records them)");
        eprintln!("eval_local: no local-* cassette committed yet (R18: the owner records them)");
    }
    for s in &scores {
        assert!(s.file.starts_with("local-") && s.file.ends_with(".json"));
        let keys: Vec<&String> = s.verdicts.keys().collect();
        let want: Vec<&String> = t.0.keys().collect();
        assert_eq!(keys, want, "{}: one verdict per bar", s.file);
        print_score(s);
    }
}

/// R18: a directory with no `local-*` cassette gives an empty report;
/// other cassettes (mode none's, T6's) are not read.
#[test]
fn r18_no_local_cassette_is_an_empty_report() {
    let root = repo_root();
    let empty = TempDir::new("empty");
    assert_eq!(
        score_cassettes(&empty.0, &root).expect("empty dir").len(),
        0
    );
    let others = TempDir::new("others");
    others.write("none-G1.json", "not even JSON");
    others.write("exp2.json", "{");
    assert_eq!(
        score_cassettes(&others.0, &root)
            .expect("only local-* files are read")
            .len(),
        0
    );
}

/// R18: a well-formed local cassette is scored (an empty one too: the
/// bars are reported, not gated).
#[test]
fn r18_a_local_cassette_is_scored_not_gated() {
    let root = repo_root();
    let d = TempDir::new("ok");
    d.write(
        "local-stub-G1.json",
        r#"{"set": "G1", "extractor": "local-v1", "items": []}"#,
    );
    d.write(
        "local-stub-G2.json",
        r#"{"set": "G2", "extractor": "local-v1", "items": [
            {"id": "G2-local-1", "statement": "Nothing the owner decided.",
             "origin": "owner_approved_proposal", "quotes": ["no such words anywhere"]}
        ]}"#,
    );
    let scores = score_cassettes(&d.0, &root).unwrap_or_else(|e| panic!("{e}"));
    let names: Vec<(&str, &str)> = scores
        .iter()
        .map(|s| (s.file.as_str(), s.set.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![("local-stub-G1.json", "G1"), ("local-stub-G2.json", "G2")],
        "every local-* file, by name"
    );
    for s in &scores {
        assert!(!s.verdicts.is_empty(), "{}: verdicts", s.file);
        print_score(s);
    }
}

/// R18: a cassette that does not parse fails the report, naming the file.
#[test]
fn r18_a_cassette_that_does_not_parse_fails() {
    let root = repo_root();
    for (name, text) in [
        ("local-bad-G1.json", "this is not JSON"),
        (
            "local-bad-G1.json",
            r#"{"set": "G1", "extractor": "local-v1"}"#,
        ),
        (
            "local-bad-G2.json",
            r#"{"set": "G2", "extractor": "local-v1", "items": [{"id": 3}]}"#,
        ),
    ] {
        let d = TempDir::new("bad");
        d.write(
            "local-good-G1.json",
            r#"{"set": "G1", "extractor": "local-v1", "items": []}"#,
        );
        d.write(name, text);
        match score_cassettes(&d.0, &root) {
            Err(e) => assert!(e.contains(name), "the error names {name}: {e}"),
            Ok(s) => panic!(
                "{name} ({text:?}) must fail the report, got {} scores",
                s.len()
            ),
        }
    }
}

/// R18: a cassette for a set with no golden set cannot be scored: an
/// error naming the file, not a silent pass.
#[test]
fn r18_a_cassette_without_a_golden_set_fails() {
    let root = repo_root();
    let d = TempDir::new("noset");
    d.write(
        "local-stub-G9.json",
        r#"{"set": "G9", "extractor": "local-v1", "items": []}"#,
    );
    match score_cassettes(&d.0, &root) {
        Err(e) => assert!(e.contains("local-stub-G9.json"), "{e}"),
        Ok(_) => panic!("a set with no golden set must fail"),
    }
}

/// R18 (review 2026-12-23, L8): a cassette's set is a plain name
/// (`[A-Za-z0-9_-]`): one that reaches outside `evals/golden/` is an error
/// naming the file, even when the path it names exists.
#[test]
fn r18_a_cassette_set_must_be_a_plain_name() {
    let root = repo_root();
    for set in ["../golden/G1", "G1/../G2", "", "G 1"] {
        let d = TempDir::new("setname");
        d.write(
            "local-stub-x.json",
            &format!(r#"{{"set": {set:?}, "extractor": "local-v1", "items": []}}"#),
        );
        match score_cassettes(&d.0, &root) {
            Err(e) => assert!(e.contains("local-stub-x.json"), "{set:?}: {e}"),
            Ok(_) => panic!("set {set:?} must be refused"),
        }
    }
}

// ---------------------------------------------------------------- the owner-run recorder

fn private_turns(root: &Path, set: &str, file: &str) -> Vec<Turn> {
    let p = root.join(".private/eval-inputs").join(file);
    let gold_text =
        fs::read_to_string(root.join(format!("evals/golden/{set}.json"))).expect("golden set");
    let gold = load_gold(&gold_text).expect("gold loads");
    let bytes = fs::read(&p)
        .unwrap_or_else(|e| panic!("the recorder needs the private input {}: {e}", p.display()));
    verify_input(&gold, &bytes).expect("input SHA-256 matches the golden set");
    parse_transcript(&String::from_utf8(bytes).expect("transcript is UTF-8"))
}

/// R18 (owner-run): with `PHRONE_LOCAL_MODEL` naming a model the local
/// runtime serves (Ollama or the llama.cpp server on `127.0.0.1`, port
/// `PHRONE_LOCAL_PORT`, default 11434) and the private G1 and G2
/// transcripts present, run the local extractor over each and write
/// `evals/cassettes/local-<model>-G1.json` and `-G2.json`; then print
/// their scores (not gated until the owner reviews this first recording,
/// 071 §7). The owner reviews and commits the files.
#[test]
#[ignore = "pending(owner-run: needs PHRONE_LOCAL_MODEL and a local runtime)"]
fn r18_record_local_cassettes() {
    let model = std::env::var("PHRONE_LOCAL_MODEL")
        .expect("PHRONE_LOCAL_MODEL names the local model to record with");
    let port: u16 = std::env::var("PHRONE_LOCAL_PORT")
        .ok()
        .map(|p| p.parse().expect("PHRONE_LOCAL_PORT is a port number"))
        .unwrap_or(11434);
    let provider = phroned::local::LocalProvider {
        addr: "127.0.0.1".into(),
        port,
        model: model.clone(),
        limit: phroned::local::CALL_LIMIT,
    };
    let root = repo_root();
    let out_dir = root.join("evals/cassettes");
    let mut written = Vec::new();
    for (set, file) in SETS {
        let turns = private_turns(&root, set, file);
        let text = local_cassette(set, &turns, &model, &provider)
            .unwrap_or_else(|e| panic!("{set}: recording failed: {e}"));
        let c = load_cassette(&text).unwrap_or_else(|e| panic!("{set}: {e}"));
        assert_eq!(c.set, set);
        assert!(c.extractor.contains("local-v1"), "{:?}", c.extractor);
        let p = out_dir.join(local_cassette_name(&model, set));
        fs::write(&p, &text).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        println!("wrote {} ({} items)", p.display(), c.items.len());
        written.push(p);
    }
    let scores = score_cassettes(&out_dir, &root).expect("the recorded cassettes score");
    for s in &scores {
        print_score(s);
    }
    for p in &written {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        assert!(
            scores.iter().any(|s| s.file == name),
            "{name} is in the report"
        );
    }
}

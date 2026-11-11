# T6 — Design

## Public API (`phrone_harness::eval`)
```rust
pub struct Turn { pub n: usize, pub id: Option<String>, pub role: String, pub text: String }
pub fn parse_transcript(text: &str) -> Vec<Turn>;
pub fn normalize(s: &str) -> String;
pub struct Evidence { pub turn: usize, pub quote: String }
pub struct GoldItem { pub id: String, pub kind: String, pub statement: String, pub origin: Option<String>, pub evidence: Vec<Evidence> }
pub struct GoldSet { pub set: String, pub input_name: String, pub input_sha256: String, pub items: Vec<GoldItem> }
pub struct CassetteItem { pub id: String, pub statement: String, pub origin: Option<String>, pub quotes: Vec<String> }
pub struct Cassette { pub set: String, pub extractor: String, pub items: Vec<CassetteItem> }
pub fn load_gold(json: &str) -> Result<GoldSet, String>;
pub fn load_cassette(json: &str) -> Result<Cassette, String>;
pub fn verify_input(gold: &GoldSet, input_bytes: &[u8]) -> Result<(), String>;   // sha256 match
pub struct Pair { pub gold: String, pub extracted: String, pub score: f64 }
pub struct Report { pub pairs: Vec<Pair>, pub unpaired_gold: Vec<String>, pub unpaired_extracted: Vec<String>,
                    pub unlocated: Vec<String>, pub doubtful: Vec<String>,
                    pub recall: f64, pub precision: f64, pub origin_accuracy: Option<f64>, pub assistant_credited_to_owner: Option<usize> }
pub fn score(gold: &GoldSet, cassette: &Cassette, transcript: &[Turn]) -> Report;
pub struct Thresholds(pub std::collections::BTreeMap<String, f64>);
pub fn parse_thresholds(text: &str) -> Result<Thresholds, String>;               // `key = number` lines, `#` comments
pub enum Verdict { Pass, Fail { got: f64, bar: f64 }, NotMeasured }
pub fn check(report: &Report, t: &Thresholds) -> std::collections::BTreeMap<String, Verdict>;
```
- Keys in thresholds.toml: `decision_precision_min`, `decision_recall_min`, `origin_accuracy_min`, `assistant_credited_to_owner_max`, `merge_precision_min`, `recall_precision_min`, `assumes_precision_min`.
- SHA-256 comes from `sha2` through phrone-core's dependency tree. A direct `sha2` dependency of the harness is noted (MIT OR Apache-2.0, already in the workspace).

## Files
- `evals/golden/G1.json` and `evals/thresholds.toml`: protected; written last, with the owner's approval file and trailer.
- `evals/cassettes/exp2.json`: not protected; converted mechanically.
- Tests: `harness/tests/eval.rs` for unit-level R1–R6 with synthetic data; `harness/tests/eval_g1.rs` for R8 (skips visibly without `.private/`).

## Results
- **Dry run and acceptance:** Exp 2 re-scored against G1 gives recall 23/23 and precision 23/23, with no doubtful pairs. The thresholds check passes precision and recall; origin accuracy and assistant-credited are NotMeasured, because Exp 2 recorded no origins.
- **G1 changes:**
  - **3 decisions added (owner decision):** the genuine owner decisions outside the frozen key. Their statements were written independently of the extractor's output.
  - **Origins of 012–015** are labelled `owner_initiated` (mixed origin, noted per item), as reviewed by the owner.
- **Review (read-only):** the mechanics were found correct. Fixed with tests first:
  - doubtful pairs counted;
  - no minimum match size;
  - an assistant metric that could never fail;
  - gold evidence not validated, and `###` headings inside replies starting turns;
  - a lenient thresholds parser;
  - assignment-level ties not flagged.
- **Mutation testing** (`eval.rs`, run against the eval tests only, because the invariant tests are slow and don't exercise it):
  - Run 1: 7 missed. Killed by the adjacent-fragment, stopword, one-sided-displacement, 0.10-boundary and origin-n/a tests.
  - Run 2: 124 tested, 117 caught, 7 unviable, 0 missed.
- **Decision 044** was amended twice during T6: the statement-overlap tie-break, and the ellipsis fragments (spec R4).

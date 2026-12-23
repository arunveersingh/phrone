# E1b: mutation run (2026-12-23)

`cargo mutants --in-diff <main...wp/E1b over cli/src core/src daemon/src> -j 2` at 8034c59, settings from `.cargo/mutants.toml` (decision 050: fast suite, scale and load-sensitive tests skipped). Baseline 13 s build + 95 s test. The harness (tier 2) is not mutated. Lists: `.worktrees/mut-e1b/mutants.out/`.

Kinds: **G** real gap (a test now catches it), **E** equivalent or not observable (reason given), **H** caught by a test outside the mutated package.

## Run: 333 mutants, about 4 h
271 caught, 22 unviable, **38 missed, 2 timeouts**.

### Timeouts, re-run alone (`-j 1 --timeout 900`, 19 min)
- `local.rs:139` `Reader::fill` → `Ok(true)`: a timeout again at 900 s. The read loop spins forever; the suite never finishes, so the mutant is detected.
- `writer.rs` `AbortOnDrop::drop` → `()`: **E**, missed alone (the first timeout was load). The guard only matters when the model thread unwinds, and no panic is reachable (review M3; a panic seam would be new surface). On every normal path `ExtractEnd` is sent, or the writer is already gone.

### Missed (38)
**G, 25 mutants: separate test author, each test checked by hand against its mutant.** Files `core/tests/mutation_gaps_e1b.rs` (7), `daemon/tests/mutation_gaps_e1b.rs` (9), `cli/tests/mutation_gaps_e1b.rs` (2); the fake gained `Reply::bytes` and `pause_after`.
- core `model.rs:84` (window of exactly 24,000 characters), `model.rs:126` `==` (`"}x{"`);
- core `quote.rs:57` ×2 (edit distance), `:86` (fragments in order), `:95` ×2 (`word_count`), `:100` ×2 (`quote_hay`);
- daemon `local.rs:26` (`MAX_HEAD`), `:160` ×2 (a line exactly at its max), `:196` (status line), `:212` ×3 and `:213` ×2 (headers of exactly 16 KiB, and one byte over), `:251` ×2 (chunked body of exactly 1 MiB), `:264` (Content-Length exactly 1 MiB), `:271` (body to the close, exactly 1 MiB);
- cli `main.rs:250` ×2 (`--port 0` is a usage error; 1 and 65535 are valid).

**E, 12 mutants:**
- `model.rs:126` `<` → `<=`: the first `{` and the last `}` are never the same byte.
- `model.rs:194` `>` → `>=`: `p` is an agent turn and `a` an owner turn, so `a == p` never passes the other checks.
- `writer.rs:1138` `+=` → `-=`, `*=` (`skipped_sessions` in `model_write`): unreachable within a run. A session goes to the model only when `model_index` was present in the rules phase, and it stays cached; store slots are opened only at start. Kept as a guard.
- `local.rs:108` ×3 and `:122` ×3: the `Interrupted` retry in send and receive; EINTR cannot be induced from a test.
- `local.rs:78` and `:79` ×3 (`settle`, V1d): macOS refuses a socket timeout with EINVAL once a Unix-socket peer has closed. On these TCP tests it never happens, so the guard is not observable; kept for the same platform behaviour.

**H, 1 mutant:** `local.rs:55` `connected` → `vec![]` (testing only). Checked by hand: `harness/tests/steps_e1b.rs` fails 2 tests (`r16_s19_case2_passes`, `r16_s19_case2_connects_only_to_the_fake_runtime`).

No unexplained survivor.

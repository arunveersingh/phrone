# D2d mutation testing (gate 4)

Run 2026-12-29 on the lines D2d changes (`cargo mutants --in-diff`, core, anchor, daemon, cli; fast suite per `.cargo/mutants.toml`, `-j 2`).

| Run | Mutants | Caught | Unviable | Missed | Timeout |
|---|---|---|---|---|---|
| 1 (all changed lines) | 102 | 82 | 10 | 10 | 0 |
| 2 (`--iterate`, the 10 missed, after new tests) | 10 | 10 | 0 | 0 | 0 |

Missed in run 1, and the test added for each:
- `daemon/src/anchor.rs` `Accepts::remove` → `()`: an acceptance outlived its ack, so a role flagged again in the same run would be re-accepted without a check. `d2d_r9_acceptance_is_spent_by_its_ack`.
- `cli/src/main.rs:86` routing guard → `true`: plain `phrone anchor` would go to `accept`. `d2d_r9_accept_routing_and_missing_role_reason`.
- `cli/src/main.rs:195` guard → `true`: a flag taken as the role (still refused, other reason). Same test (reason "needs a role").
- `cli/src/anchor.rs:149` `>` → `>=`: an empty "not open" heading. `d2d_r12_no_not_open_heading_when_none`.
- `anchor/src/lib.rs:98` field-count arm deleted: still refused, as "unknown verb". `d2d_r2_wrong_field_count_names_the_reason`.
- `core/src/anchor.rs:267` (three, `..` branch of `project_role`): `d2d_h2_project_role_keeps_parent_components_exactly`.
- `core/src/anchor.rs:280` `time_rfc3339` (two): `d2d_r8_time_rfc3339_known_values`.

No unexplained survivors.

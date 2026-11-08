# Phrone — First Principles (2026-11-08)

The anchor document. The plan, blueprint, specs and decisions should trace back to the needs and constraints here. If a feature can't be traced to a need below, it doesn't belong in v1.

## 1. What a decision is

A decision is a **commitment that settles a question so it doesn't have to be answered again**: a chosen answer, over alternatives, within a scope, for reasons, **resting on earlier answers**.

Its value is entirely in the future: a decision that doesn't constrain later action is just a past event.

## 2. Why decisions stop working

1. **They are made in conversation**, and conversations vanish (Exp 1: ~5 decisions/week in permission prompts; Exp 2: 20+ in one conversation).
2. **Whoever acts next doesn't remember them**: a new agent session, a teammate, or the owner months later.
3. **The reason fades faster than the choice.** Without the why, nobody can tell when a decision no longer applies.
4. **Decisions rest on other decisions.** When an early answer changes, the later ones silently become wrong.

## 3. The needs

| Need | In plain words | Frequency |
|---|---|---|
| **A. Consistency** | "Don't contradict what we decided." | daily |
| **B. No re-deciding** | "Don't make me answer the same question twice." (gRPC vs HTTP was asked twice in session 2) | daily |
| **C. Revisit at the right time** | "Tell me when an old decision's basis changed." | weekly |
| **D. Explain** | "Why did we do this?" | occasional |
| **E. Decide like me** | "Handle what I haven't decided, the way I would." | aspirational; earned only after A–D work and enough confirmed decisions exist |

## 4. What must be stored (derived from the needs)

| To serve | Keep |
|---|---|
| A | the **answer** and its **scope** |
| B | the **question** it answered, recognisable in any wording (verbatim instances → one canonical question) |
| C | its **assumptions**: which earlier answers it rests on, and the reasons |
| D | the **evidence**: who, when, exact words, alternatives rejected, origin (owner's idea or approved proposal) |
| E | many confirmed decisions, so **principles** can emerge |

```
QUESTION (canonical, scoped) ◄─answers─ DECISION ─assumes─► earlier DECISIONS
   ▲ same_as                              │ raises
 "asked as…" (verbatim)                   ▼
                                       next QUESTIONS
```

The chain of decisions is not optional: without `assumes`, need C cannot be met.

## 5. Constraints on any real solution

1. **The human is the source of truth.** Nothing becomes binding without the owner's confirmation (Exp 2b: assistant judgment leaks into "owner" decisions).
2. **Capture costs ~zero.** It comes from conversations already happening; people don't write ADRs.
3. **Confirming is tiny.** Seconds per decision, at a natural pause, skippable.
4. **Recall happens at the moment of need**, when the question comes up again, not when someone remembers to look.
5. **Readable without the tool.** Plain text; decisions outlive Phrone.
6. **Decisions belong to their scope.** Project decisions travel with the project; personal judgment stays private.
7. **Revisable with history.** Changing your mind is normal; losing the old reason is not.

## 6. Why existing tools fail

| Tool | Gets right | Fails at |
|---|---|---|
| ADRs / decision docs | why, alternatives | capture cost; recall at the moment of need |
| AGENTS.md / CLAUDE.md | delivered to the agent | no why, no assumptions, no staleness; unbounded growth |
| Vendor agent memory | automatic | opaque, unconfirmed, not portable, unstructured |
| Chat history | captures everything | unstructured, unfindable, never resurfaces |

## 7. The loop

```
 ① NOTICE   a question got answered (after the session, never in the way)
 ② PROPOSE  question · answer · why · alternatives · assumes · raises · evidence · origin
 ③ CONFIRM  owner: yes / edit / no (≤ 5 per session)
 ④ RECORD   plain text; project → repo (git), personal → private store
 ⑤ RECALL   same question again → "Decided on <date>: X, because Y. Still true?"   (A, B)
 ⑥ REVISIT  an assumption changed → dependents flagged "needs review"            (C)
 ⑦ LEARN    later: patterns → principles → decide like the owner                 (E)
```

## 8. Consequences for the plan

1. The core product is **⑤ recall and ⑥ revisit**; compiling to AGENTS.md / CLAUDE.md is one delivery channel for ⑤.
2. The **question + assumptions chain** is part of capture from step 1.
3. **Acting on the owner's behalf (E)** is a later layer, earned by data (consistent with decision 028).
4. **Hash chains and crypto are not required by any v1 need.** ~~Explanation (D) for project decisions is served by git~~ Superseded by decision 036: each project has its own SQLite db with its own event history; `phrone export` keeps decisions readable without Phrone.
5. **Not coding-specific** (decision 001). Coding comes first only because its conversations are already saved as files.

## 9. Riskiest assumptions

| # | Assumption | Cheapest test |
|---|---|---|
| R1 | The same question can be recognised in different words, and decisions can be linked into a chain | Rebuild the question chain from sessions 1 + 2 (Exp Q1) |
| R2 | Surfacing "you decided X" when a question returns is welcome, not annoying | Replay sessions; count real repeats; owner rates each prompt useful / noise |
| R3 | Confirming costs < 2 minutes per session | Time the owner confirming one session's candidates |
| R4 | Assumption links catch real staleness | Long-term, during dogfooding |

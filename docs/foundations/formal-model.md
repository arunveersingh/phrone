# Phrone — Formal Model (2026-11-08)

The math behind the object model in decisions 030 and 031 and `spec/decision-record-v0.md`. Each structure is tied to a guarantee the product depends on, and every guarantee can be checked by a verifier. The math proves the bookkeeping is sound. It does **not** prove extraction is good: that is empirical (experiments 2, 2b, Q1).

## 0. Notation

| Symbol | Meaning |
|---|---|
| $L = (e_1,\dots,e_n)$ | the event log (append-only) |
| $W, Q, D, F, P, A$ | wordings, questions, decisions, facts, principles, compiled artifacts |
| $V = W \cup Q \cup D \cup F \cup P \cup A$ | all objects |
| $\Lambda$ | link types: `same_as`, `part_of`, `answers`, `raises`, `assumes`, `supersedes`, `reverses`, `follows` |
| $t(x)$ | time an object was first confirmed |
| $\mathrm{act}(e)$ | actor of an event: you, Phrone, world, or system |

## 1. State is a fold over an append-only log (event sourcing)

$$S_n = \delta(\dots\delta(\delta(S_0, e_1), e_2)\dots, e_n) = \mathrm{fold}(\delta, S_0, L)$$

- $\delta$ is a **pure, total** function. The same log always gives the same state on any machine, so every view (feed, chain diagram, indexes, compiled files) is a **derived** value.
- Nothing is updated in place. An edit is an event $e_{n+1}$, so history is never lost (first-principles constraint 7).
- **Guarantee G1, deterministic replay:** $L = L' \Rightarrow S = S'$. The verifier re-runs the fold and compares.

## 2. Tamper evidence: the hash chain

$$e_1.\mathit{prev} = \mathrm{null}, \qquad e_i.\mathit{prev} = h_{i-1}, \qquad h_i = H\big(\mathrm{JCS}(e_i)\big)$$

$H$ is SHA-256 and JCS is canonical JSON (RFC 8785). The link to the previous event lives inside each event (`header.prev`, record spec §2), and $e_i$ is the stored form, with content as ciphertext (§3; decision 038).

- If any $e_j$ changes, every $h_i$ with $i \ge j$ changes (by collision resistance of $H$). Publishing or anchoring $h_n$ therefore commits to the entire history.
- **Guarantee G2:** an undetected edit to the past requires a hash collision.
- Decision 026 limits this guarantee: an agent running as the same user can rewrite the whole chain unless $h_n$ is anchored somewhere it cannot write.

## 3. Forgetting without breaking the chain (crypto-shredding)

Each decision $d$ has its own key $k_d$. Content is stored as $c' = \mathrm{Enc}_{k_d}(c)$, and the chain hashes $c'$, not $c$.

- **Forget** = destroy $k_d$ and purge every derived index. $c'$ becomes unreadable, while $h_i$ (computed over $c'$) still verifies.
- **G3:** after forgetting, the chain still verifies and the content cannot be recovered.
- The hash must cover the ciphertext (or a salted commitment), never the plaintext. Otherwise short content ("yes") could be recovered by guessing and hashing.

## 4. Objects and links form a typed graph

$$G = (V, E), \qquad E \subseteq V \times V \times \Lambda$$

Each link type has a **signature**, and a link that breaks it is rejected at write time:

| $\lambda$ | from → to | Mathematical shape | Why that shape |
|---|---|---|---|
| `same_as` | $W \to Q$ | **function** (each wording has at most one question) ⇒ partitions $W$ into equivalence classes | one wording cannot mean two questions |
| `part_of` | $Q \to Q$ | **DAG** (no cycles) | a question cannot be part of itself |
| `answers` | $D \to Q$ | **function** (each decision answers exactly one question) | recall needs one place to look |
| `raises` | $D \cup F \to Q$ | relation | records what came next |
| `assumes` | $D \to D \cup F$ | **strict partial order** (DAG, time-respecting) | staleness must propagate without loops |
| `supersedes` | $D \to D$ | **injective** ⇒ disjoint version chains | each decision has at most one successor |
| `follows` | any → any | relation; **excluded** from every propagation rule | sequence in time is not dependency |

### 4.1 `same_as` and scope: merging is an equivalence over (meaning, scope)

Two wordings belong to the same question only when they agree on both meaning and scope:

$$w_1 \sim w_2 \iff \mathrm{sa}(w_1) = \mathrm{sa}(w_2), \qquad \text{merge}(q_1, q_2) \text{ allowed only if } \mathrm{scope}(q_1) = \mathrm{scope}(q_2)$$

- The implementation is **union-find** keyed by scope: near-linear time, and merges are recorded as events, so they can be undone.
- This is why "May I run it?" ×3 stays as three questions: same words, different referent, so different scope (Exp Q1).

### 4.2 `assumes` is acyclic by construction

A decision may only assume objects confirmed **before** it:

$$(d, x) \in \mathrm{assumes} \Rightarrow t(x) < t(d)$$

- Time is a strict total order on confirmations, so every path in `assumes` strictly decreases $t$, and **no cycle can exist**.
- **G4:** no circular reasoning can enter the ledger.
- Revising a decision creates a new node $d'$ with a new $t(d')$. The order still holds.

### 4.3 At most one active answer per question

$$\forall q \in Q:\ \big|\{d \in D_{\mathrm{active}} : \mathrm{answers}(d) = q\}\big| \le 1$$

- A second active answer means the owner holds two answers to one question. The write is refused; the owner is asked to supersede one of them.
- **G5:** need A (consistency) holds structurally, not just by convention.

## 5. Lifecycles are finite-state machines with actor-guarded transitions

Each object type $X$ has a machine $M_X = (\Sigma_X, \Gamma, \delta_X, s_0)$:

- $\Sigma_X$: its states (proposed, active, needs review, …), drawn in section 16 of the page.
- $\Gamma$: events, each labelled with an actor.
- An object's state is the result of the fold in §1, restricted to the events about that object.

**Human gate (constraint 1).** Let $\Gamma_{\text{you}}$ be the transitions that need a `human_explicit` event. Remove them from $M_X$. Then:

$$\text{no path } s_0 \rightsquigarrow \text{Active} \text{ in } M_X \setminus \Gamma_{\text{you}}$$

- Checking this is plain graph reachability on a handful of states, done once per machine in CI.
- **G6:** Phrone cannot make anything binding by itself.

## 6. Staleness propagation (truth maintenance)

When an object $x$ is superseded, revised or withdrawn, the decisions to flag are exactly those that transitively assume it through **confirmed** links:

$$\mathrm{Flag}(x) = \{\, d \in D_{\mathrm{active}} : x \in \mathrm{assumes}^{+}(d) \,\}$$

Here $\mathrm{assumes}^{+}$ is the transitive closure.

- **Algorithm:** breadth-first search backwards from $x$. Each object and link is visited at most once, so the cost is $O(|V| + |E|)$.
- **Principles:** each principle $p$ has a basis $B(p) \subseteq D$. It is flagged when $B(p) \cap \mathrm{changed} \ne \emptyset$, or when a new decision contradicts it.
- **Compiled files:** a file is stale when $\mathrm{digest}(\text{principles in file}) \ne$ the digest recorded at apply time. It has drifted when $\mathrm{digest}(\text{file on disk}) \ne$ the digest written.
- **Prior art:** this is the justification network of a **truth-maintenance system** (Doyle, 1979), with `assumes` as justifications. The deliberate difference: a JTMS relabels beliefs automatically, while Phrone only **flags** them. The owner decides (decision 030 §4).
- **G7:** if a basis changes, every decision resting on it is flagged, and nothing else is: `follows` links never flag.

## 7. Conflicts resolve deterministically (provenance order)

When several events resolve the same item, provenance ranks are totally ordered:

$$\text{human\_explicit} > \text{human\_observed} > \text{backfill} > \text{human\_inferred} > \text{mined} > \text{platform} > \text{engine}$$

The effective value is the maximum under the pair (rank, time):

$$\mathrm{eff}(x) = \operatorname*{arg\,max}_{e \,\in\, \mathrm{events}(x)} \big(\mathrm{rank}(e),\ t(e)\big)$$

- `max` is associative, commutative and idempotent (a join-semilattice). So the result does not depend on arrival order, and two devices that see the same events agree.
- This is the same property CRDTs rely on, which leaves room for multi-device sync later.
- **G8:** a weaker source can never silently override you.

## 8. Recall is a decision under asymmetric costs

When a new wording $w'$ arrives:
- **Candidates:** only questions in the same scope, $Q_s = \{q : \mathrm{scope}(q) = \mathrm{scope}(w')\}$.
- **Score:** $s(q) = \max_{w \in \mathrm{sa}^{-1}(q)} \mathrm{sim}(w', w)$, the best match against the question's existing wordings.
- **Show** "Decided on …, still true?" when $P(\text{same} \mid s) \cdot b > (1 - P(\text{same} \mid s)) \cdot c$, where:
  - $b$ is the benefit of avoiding a re-decision;
  - $c$ is the annoyance of a wrong prompt.

That gives a threshold:

$$P(\text{same} \mid s) > \frac{c}{b + c}$$

- With $c > b$ (a wrong prompt hurts more than a missed one), the bar is high. That is R2 in first-principles.
- Calibrating $P(\text{same} \mid s)$ needs labelled pairs. Exp Q1 produced the first set: 15 merge groups plus the deliberately-not-merged pairs as negatives.

## 9. Principle confidence (Beta–Binomial)

A principle with $k$ supporting and $m$ contradicting confirmed decisions has accuracy

$$\theta \sim \mathrm{Beta}(k + 1,\ m + 1)$$

- Phrone **proposes** it only when the 5th percentile of $\theta$ is above $\tau = 0.7$ (decision 055). Three agreeing decisions are therefore not enough (0.473), but 12 of 13 are (0.703).
- Evidence weights from decision 017 (hypothetical decisions count 0.5) enter as fractional counts.

## 10. Metrics as formulas

| Metric | Formula | Tests |
|---|---|---|
| **Repeat-catch rate** (north star, decision 037) | $\dfrac{\#\{w' : \mathrm{sa}(w') \text{ already answered and recall shown and accepted}\}}{\#\{w' : \mathrm{sa}(w') \text{ already answered}\}}$ per week | need B |
| Flag precision | $\dfrac{\#\text{flags that led to revise or reverse}}{\#\text{flags}}$ | R4 |
| Review cost | median seconds per confirmed item; total per session | R3 (< 2 min) |
| Merge precision | $\dfrac{\#\text{correct same\_as}}{\#\text{same\_as}}$ (Exp Q1: ≤ 1 wrong of 15 groups) | R1 |

## 11. Invariants a verifier checks

| # | Invariant | Check |
|---|---|---|
| I1 | Chain integrity | recompute every $h_i$ (§2) |
| I2 | Link signatures | every link matches its type signature (§4) |
| I3 | `assumes` is time-ordered, hence acyclic | $t(x) < t(d)$ for every `assumes` link (§4.2) |
| I4 | At most one active answer per question | count per $q$ (§4.3) |
| I5 | Human gate | every active fact and principle has a `human_explicit` event; every active decision has one **or** an `engine_auto_confirmed` event inside an unrevoked `autonomy.earned` window for its category (§5, §13) |
| I6 | Forgotten means gone | no plaintext of a forgotten item in any index (§3) |
| I7 | Flags come only from confirmed `assumes` links | recompute $\mathrm{Flag}$ and compare (§6) |
| I8 | Replay determinism | fold twice, compare state digests (§1) |
| I9 | No self-training | inputs of every `learning.updated` are owner-reviewed events: `human_explicit` events, audited auto-confirms, and auto-confirms the owner saw in a weekly digest without objecting (§12, decision 055) |

## 12. Learning without self-reference (decision 032)

Let $R$ be the set of owner-reviewed events. Every learning loop $L_1 \dots L_4$ is a function of $R$ only:

$$\theta_{t+1} = \mathrm{update}(\theta_t,\ R_{\le t}), \qquad \text{inputs} \cap \{\text{engine\_auto\_confirmed, neither audited nor seen in a digest}\} = \emptyset$$

- An auto-confirm counts once audited, or once the owner saw it in the weekly digest without objecting (decision 032 §3, decision 055).

- This blocks the feedback loop in which Phrone's errors become its own training data.
- `learning.updated` records the Merkle root of its inputs, so a verifier can check that the rule held.

## 13. Earned autonomy (L5)

For a category $c$, let $a$ be the number of candidates the owner accepted unedited and $r$ the number edited or rejected. The precision is

$$\pi_c \sim \mathrm{Beta}(a + 1,\ r + 1)$$

| Rule | Condition |
|---|---|
| **Unlock** | $Q_{0.05}(\pi_c) \ge 0.95$ and $a + r \ge 50$ |
| **Audit** | each auto-confirmed item is sent to the owner with probability $\rho = 0.05$; audited outcomes update $a$ and $r$ |
| **Revoke** | as soon as $Q_{0.05}(\pi_c) < 0.95$; the category's auto-confirmed decisions not yet audited or digest-seen stop being active and return to the review queue (I5, decision 055) |

- The audits keep the estimate unbiased: the audited sample is uniformly random.
- **Expected review load:** with $N_c$ candidates per week in category $c$, the owner sees
  $$\sum_{c\ \text{unlocked}} \rho N_c + \sum_{c\ \text{locked}} N_c$$
  items. "Getting smarter" means this number falls.

## 14. What the math does not cover

- Whether the extractor finds the right questions and decisions (empirical: Exp 2, 2b, Q1).
- Whether resurfacing is welcome (R2) or confirming is cheap (R3): user studies.
- Whether `assumes` links catch real staleness (R4): long-term dogfooding.
- The same-user attacker (decision 026): integrity holds only up to the last external anchor.

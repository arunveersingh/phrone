# Event kinds for the lifecycle steps (draft for owner review, Y14)

**Rule.** A step taken by you (`You`, `YouDelete`) or proposed by Phrone becomes an **event**. A step that is only a consequence of other events is **derived** by replay and gets no event of its own. A `World` step becomes an event when someone records the change (a revised fact). Every event body carries `object_id` and `transition` (the number), so replay can check it against the machine. Existing kinds are kept where they fit (*kept*).

| Object | # | Step | Event kind | Notes |
|---|---|---|---|---|
| Decision | 1 | Phrone proposes | `decision.proposed` | with quote, origin, alternatives |
| | 2 | you confirm | `decision.confirmed` | `human_explicit` |
| | 3 | you reject | `decision.rejected` | never evidence (S10) |
| | 4 | something it assumes changed | derived | from a superseded, reversed or deleted decision, or a revised or withdrawn fact (C4 flags) |
| | 5 | you re-confirm | `decision.reconfirmed` | clears the flag |
| | 6 | you revise | `decision.superseded` | names the new decision |
| | 7 | you change your mind | `decision.reversed` | |
| | 8 | you delete | `decision.excluded` / `decision.retracted` / `decision.forgotten` (*kept*, 6.11–6.13) | three levels |
| Question | 1 | Phrone records | `question.recorded` (*kept*, 6.22) | engine or mined, so proposed |
| | 2 | you confirm | `question.confirmed` | |
| | 3 | you merge | `question.merged` | into another question |
| | 4 | you reject | `question.rejected` | |
| | 5 | answered | derived | an `answers` link is confirmed and the decision is active |
| | 6 | answer gone | derived | the answering decision was superseded, reversed or deleted |
| | 7 | asked again | `question.asked_again` | a new wording attached; recall shown |
| Wording | 1 | captured | `wording.captured` | verbatim text is encrypted content (C2) |
| | 2 | linked | derived | from a confirmed `same_as` link |
| | 3 | forgotten | `wording.forgotten` | destroys its key (C2) |
| Fact | 1 | Phrone proposes | `fact.recorded` (*kept*, 6.22b) | engine or mined, so proposed |
| | 2 | you add one | `fact.recorded` (*kept*) | `human_explicit`, so Current |
| | 3 | you confirm | `fact.confirmed` | |
| | 4 | you reject | `fact.rejected` | |
| | 5 | value changed | `fact.revised` (*kept*) | old value kept as history |
| | 6 | unused | derived | no active decision assumes it |
| | 7 | used again | derived | a new decision assumes it |
| | 8 | you clean it up | `fact.removed` | owner clean-up of an unused fact |
| | 9 | no longer true | `fact.withdrawn` (*kept*) | |
| Link | 1 | proposed | `link.proposed` (*kept*, 6.23) | |
| | 2 | confirmed | `link.confirmed` (*kept*) | |
| | 3 | rejected | `link.rejected` (*kept*) | |
| | 4 | to history | derived | one end superseded |
| | 5 | content gone | derived | one end forgotten |
| Principle | 1 / 2 | introduced | `principle.introduced` (*kept*, 6.6) | engine gives Proposed; written by you gives Active |
| | 3 | you accept | `principle.accepted` | |
| | 4 | you reject | `principle.rejected` | |
| | 5 | needs review | derived | its basis changed (C4) |
| | 6 | you re-confirm | `principle.reconfirmed` | |
| | 7 | you revise | `principle.revised` (*kept*) | |
| | 8 | you retire | `principle.retired` (*kept*) | |
| Compiled file | 1 / 4 / 6 | preview | `artifacts.previewed` | a diff only, nothing written |
| | 2 | you apply | `artifacts.compiled` (*kept*, 6.21) | |
| | 3 | stale | derived | a principle in it changed |
| | 5 | hand-edited | `artifacts.drift_detected` | digest mismatch seen |
| Review flag | 1 | raised | `review.flagged` (*kept*, 6.24) | |
| | 2 | you clear | `review.cleared` (*kept*) | |

**Totals:**
- 20 new kinds;
- 16 existing kinds kept;
- 10 derived steps with no event.

(Corrected 2026-11-22, owner answer to Y22: the totals first said 14 and 12; counted from the rows above.)

**C3 covers** Decision, Question, Wording, Fact and Link. Principle, compiled file and review flag come with their own items.

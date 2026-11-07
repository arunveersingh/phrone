# Question chain rebuilt from sessions 1–2

Source: `sessions-1-2.txt` only. Turn ids are S1-n / S2-n. "A" = assistant, "O" = owner, "G" = Grok (another AI, inside the thread the owner pasted at S1-8).
Left out as non-design: the test paste (S1-2), "stop" (S1-4), requests to produce things (the page S2-6, commits, the zip build itself), and the visual-style feedback (S2-8).
Experiment results are recorded as **findings** (E1, E2, E2b), not as owner decisions. Decisions may still `assume` them.

## 1. Canonical questions

| id | statement | scope | status | inferred | instances (turn: verbatim) |
|---|---|---|---|---|---|
| Q1 | Which library is worth building for 2027–2028? | owner / idea search | answered implicitly (owner went on with the trace library, never chose explicitly) | no | S1-8 O: "I want to build a library which is worth building in 2027, 2028"; S1-8 G: "Which of these … feels closest to something you'd actually want to own" |
| Q2 | Which domain should the library focus on? | idea search | answered | no | S1-8 G: "Which domain or focus area feels most valuable" |
| Q3 | Which language/ecosystem? | idea search | answered | no | S1-8 G: "Preferred language / ecosystem for the library?" |
| Q4 | What is the library's primary goal? | idea search | answered | no | S1-8 G: "Primary goal for the library?" |
| Q5 | Which candidate has the most adoption potential? | idea search | answered (by G, informational) | no | S1-8 O: "Which of these have the most adoption potential" |
| Q6 | What does a verifiable decision/effect trace library involve? | idea search | answered (by G, informational) | no | S1-8 O: "verifiable decision/effect trace -- explain more?" |
| Q7 | What can be built in the trace direction? | idea search | answered (by G, informational) | no | S1-8 O: "what can be done in this direction?" |
| Q8 | Generic agent evidence, or agentic payments as the wedge? | project / positioning | answered | no | S1-11 A: "Whether the wedge is generic agent evidence or agentic payments specifically" |
| Q9 | What exactly is being built? | project / product | answered | no | S1-10 O: "so tell me what we are building as per your undersatnding" |
| Q10 | Act in the owner's own workflows first, or a public product for others? | project / audience | answered | no | S1-13 A: "act for you in your own workflows first, or … generic library" |
| Q11 | How do end users reach and configure the installed product? | project / UX | answered | yes | (implicit in S1-16 O: "everythign must be doable from UI") |
| Q12 | Which stack delivers the UI (Rust daemon + Tauri)? | project / architecture | answered | no | S2-47 A: "004 (stack): Rust daemon + Tauri desktop UI." |
| Q13 | Can the user view/filter, add and delete decisions from the UI? (compound) | project / UX | answered | no | S1-18 O: "what if I want to delte some decision or add some decision" |
| Q13a | Can the user view and filter decisions? | project / UX | answered | no | S1-18 O: "or just see and filter some decisiions???" |
| Q13b | Can the user add decisions? | project / UX | answered | no | S1-18 O: "add some decision from UI too??" |
| Q13c | Can the user delete decisions? | project / UX | answered | no | S1-18 O: "what if I want to delte some decision" |
| Q14 | How do edits and deletes work with an append-only verifiable record? | project / record | answered | no | S2-47 A: "005 (mechanism): append-only event log; delete in three levels" |
| Q15 | How will work be planned and resumed across sessions? | project / process | answered (A built PLAN.md, /resume, /checkpoint; no explicit owner approval) | no | S1-20 O: "how will you resume, and any workflow you wnat to create??" |
| Q16 | Should the project folder be a git repo? | project / process | answered | no | S1-21 A: "I left `git init` as the last Phase 0 item … your call" |
| Q17 | What is the next action (competitor survey, then schema)? | project / process | answered | no | S1-21 A: "Say the word and I will start the survey now" |
| Q18 | Reuse in-toto/DSSE/Ed25519 instead of inventing an envelope? | project / record format | answered | no | S2-47 A: "006: reuse in-toto/DSSE/Ed25519 envelopes" |
| Q19 | Is the trace layer the differentiator? | project / strategy | answered | no | S2-47 A: "the trace layer isn't the differentiator" |
| Q20 | Will what we build survive advances up to 2030? | project / strategy | answered by A only (durability rule, never approved; owner pushed back at S1-28) | no | S1-26 O: "what we are building survive advancements till 2030" |
| Q21 | End-user app only, or infrastructure others embed in their agents/products? | project / product | answered | yes | (implicit in S1-28 O: "people should be able to plug it in") |
| Q22 | Which licence? | project / licensing | answered | no | S2-47 A: "007 (consequences): Apache-2.0 licence" |
| Q23 | Multi-principal from v0? | project / record | answered | no | S2-47 A: "multi-principal from v0" |
| Q24 | Are SDKs first-class? | project / roadmap | answered | no | S2-47 A: "SDKs first-class" |
| Q25 | Team decisions: several principals per record, or one plus a team link? | project / record schema | answered | no | S1-29 A: "two new open questions on team decisions"; S2-25 A: "Team decisions: one principal per record plus a link"; S2-35 A: "can one decision have several principals" |
| Q26 | What is the project's name? | project / naming | answered | no | S1-37 O: "choose a great name, futuristic one"; S2-47 A: "Name: Phrone."; S2-48 O: "can you think of a better name and suggest me"; S2-49 A: "Which do you prefer?" |
| Q27 | Which transport for the local API: gRPC or HTTP+JSON? | project / API | answered | no | S2-1 A: "HTTP over a socket rather than gRPC"; S2-3 A: "Is HTTP over a local socket fine, or … gRPC?"; S2-4 O: "which one is more efficient - grpc or http?"; S2-18 O: "is grpc better or http+json in this case?"; S2-19 A: "Shall I record it that way?" |
| Q28 | Do engine-proposed principles stay inactive until accepted? | project / engine | answered | no | S2-3 A: "Should engine-proposed principles stay inactive until you accept them?"; S2-4 O: (same text) "yes" |
| Q29 | May embedders write raw events, or only use typed calls? | project / API | answered | no | S2-3 A: "Should embedders be allowed to write raw events"; S2-4 O: (same text) "explain teh pros and cons" |
| Q30 | What makes the write path robust? | project / API | answered (A; folded into the answer to Q29) | no | S2-4 O: "what is important for a robust solution" |
| Q31 | Which domain will the project use? | project / naming | answered | yes | (implicit in S2-4 O: "we will use reasonfrom.com") |
| Q32 | What proof must an embedder give before writing `human_explicit`? | project / API | open | no | S2-1 A: "what proof an embedder must give before it may write `human_explicit`" |
| Q33 | Should users be able to train models on their decisions? | project / use case | answered | no | S2-10 O: "if someone wants to train the models … should be able to" |
| Q34 | What form should training data take (raw dump or something else)? | project / training | answered | no | S2-10 O: "do we need to provide a dump of these or what" |
| Q35 | Who may receive training datasets? | project / training | answered | no | S2-11 A: "who may receive a dataset?"; S2-13 A: "Still open: who may receive one?"; S2-25 A: "Who may receive training datasets?"; S2-35 A: "Training datasets: who may receive them?" |
| Q36 | Should codebases be scanned into decisions, validated, and compiled into tool artifacts? (compound) | project / feature | answered | no | S2-12 O: "it scans the code base, builds the decisions" |
| Q36a | Scan the codebase to build decisions? | project / feature | answered | no | S2-12 O: "scans the code base, builds the decisions" |
| Q36b | How are mined decisions validated? | project / feature | answered | no | S2-12 O: "ofcourse follow the validation process" |
| Q36c | Compile into each tool's artifacts (skills, steering, rules)? | project / feature | answered | no | S2-12 O: "converted into the rigth set of AI artifacts like skills" |
| Q36d | Provide mined decisions for training? | project / feature | answered (through Q33–Q35) | no | S2-12 O: "and ofcouse can be provided for training" |
| Q37 | Are mining and compiling part of the engine or separate? | project / architecture | answered (A, informational) | no | S2-14 O: "our engine is involved right or tehse are separate features" |
| Q38 | Do the new features change the design and solution? | project / design | answered (A, informational) | no | S2-16 O: "introducing tehse features will impact the deisgna dn solution too?" |
| Q39 | Are we still in the design phase? | project / process | answered (A: yes, Phase 0) | no | S2-16 O: "are we yet at the design phase?" |
| Q40 | Bump the schema to v0.1 now? | project / versioning | answered | no | S2-17 A: "I bump the schema to v0.1"; S2-17 A: "Shall I go ahead with this order?" |
| Q41 | Which LLM provider while dogfooding? | project / AI models | answered | no | S2-25 A: "Which LLM provider for extraction and mining while dogfooding?" |
| Q42 | Must Phrone depend on a cloud LLM, or offer local / no-LLM modes? (compound) | project / AI models | answered | no | S2-26 O: "why not option to not enable claude and just enable local" |
| Q43 | What do extraction and mining mean? | project / AI models | answered (A, informational) | no | S2-26 O: "explain what doees ectarction and mining means?" |
| Q44 | Is the API cost too high? | project / AI models | answered (A, informational) | no | S2-26 O: "does it mean too much api cost?" |
| Q45 | Usage, pros and cons of local vs cloud? | project / AI models | answered (A, informational) | no | S2-26 O: "help me understand usage and pros and cons of both" |
| Q46 | Which features need an LLM? | project / AI models | answered | no | S2-28 O: "and this will be required for which feature?" |
| Q47 | Default to local/none with cloud opt-in, or default to cloud? | project / AI models | answered | no | S2-33 A: "am I right to treat local or none as the default" |
| Q48 | Should data be stored semantically, and does it help? | project / storage | answered | no | S2-30 O: "why can't we stored the data sementically..... ??? does it help ??" |
| Q49 | Do hypotheticals count less than real decisions? | project / engine | answered | no | S2-25 A: "Hypotheticals … should they count less than real decisions?"; S2-35 A: "do they count less than real decisions?" |
| Q50 | Mine other people's repos? | project / mining | answered | no | S2-25 A: "Other people's repos … scan them?"; S2-35 A: "mine them?" |
| Q51 | May the engine infer stakes without the owner confirming? | project / engine | answered | no | S2-25 A: "how much may the engine infer about how risky"; S2-35 A: "may the engine infer how risky an action is" |
| Q52 | Interoperate with Tracekit / TRACE? | project / standards | answered | no | S2-25 A: "Interoperability with Tracekit / TRACE formats in v1?"; S2-35 A: "Interoperability with Tracekit / TRACE formats?" |
| Q53 | When to register the name and packages? | project / naming | answered | yes | (implicit; S2-3 A: "Register the name today.") |
| Q54 | Which files go to reviewers? | project / review | answered (A gave a list) | no | S2-24 O: "which files to provide?" |
| Q55 | How is the review pack delivered (brief, private link, or owner shares files)? | project / review | answered | no | S2-25 A: "I can write a one-page `REVIEW-BRIEF.md`"; S2-35 A: "do you want the `REVIEW-BRIEF.md` and/or a private link" |
| Q56 | Should the whole idea and work be red-teamed independently? | project / process | answered | yes | (implicit in S2-40 O: "start a fresh sub-agent to red team this whole idea") |
| Q57 | How to proceed after the red team? (compound) | project / process | answered | no | S2-41 A: "How do you want to proceed? Options: (a)…" |
| Q58 | Pause the contract freeze and prove the idea first? | project / roadmap | answered | yes | (part of option (a), S2-41 A: "Pause the JSON Schema work.") |
| Q59 | Which events open a decision point? | project / capture | answered | yes | (red-team F2, S2-41) |
| Q60 | Can outcomes the engine acted on count as evidence? | project / engine | answered | yes | (red-team F1, S2-41) |
| Q61 | How is silence treated? | project / capture | answered | yes | (S2-41 A: "Inferring 'deny' from silence is noise") |
| Q62 | How do shell principles match commands? | project / engine | answered | yes | (red-team F4, S2-41) |
| Q63 | What threat model applies, given the agent shares the machine? | project / security | answered | yes | (red-team F3, S2-41) |
| Q64 | Do permission prompts carry enough owner decisions to learn from? | project / capture | answered (finding E1: no) | no | S2-41 A: "Count real prompted decisions per week"; S2-57 A: "Can permission prompts teach it?" |
| Q65 | Can an LLM recover the owner's decisions from conversations? | project / capture | answered (findings E2, E2b: yes) | no | S2-43 A: "Can an LLM recover your decisions from a conversation?"; S2-57 A: "Can we extract it from chats?"; S2-65 A: "can chats teach it?" |
| Q66 | Run experiment 2 (session-2 transcript)? | project / process | answered | no | S2-43 A: "May I run it?" |
| Q67 | Run experiment 2b (session-1 transcript)? | project / process | answered | no | S2-45 A: "May I run it?" |
| Q68 | What is v1's scope? | project / roadmap | answered | no | S2-41 A: "After experiments 1 and 2, decide the scope."; S2-47 A: "v1 scope (proposed decision 028)"; S2-57 A: "So what is v1?" |
| Q69 | Does the owner own reasonfrom.com, and is it meant for Phrone? | project / naming | open | no | S2-49 A: "If that site is meant for something else"; S2-51 A: "please confirm it's yours and intended for Phrone" |
| Q70 | Rebuild the review zip first, or write the threat model first? | project / process | answered | no | S2-51 A: "Shall I start on those, or rebuild the zip first?" |
| Q71 | Are decisions linked to each other, and traceable? (compound) | project / record | open (030 proposed, not approved) | no | S2-54 O: "will decision be linked to each other and will they be traceable??" |
| Q71a | Are decisions linked to each other? | project / record | open | no | S2-54 O: "will decision be linked to each other" |
| Q71b | Are decisions traceable? | project / record | answered (A: yes, to their sources) | no | S2-54 O: "will they be traceable??" |
| Q72 | Should decisions be modelled as a chain of questions and answers? | project / record model | open (proposal, untested) | no | S2-56 O: "we ask a question and get the answer … then ask next question"; S2-66 O: (same text repeated) |
| Q73 | How are questions stored? (compound) | project / record model | open | no | S2-58 O: "but how will you store questions?" |
| Q73a | How is one question asked in many wordings handled? | project / record model | open | no | S2-58 O: "a question can be asked in many different ways" |
| Q73b | How is a question that holds several questions handled? | project / record model | open | no | S2-58 O: "a single question in itself can mean a series of question" |
| Q74 | Run the question-chain (R1) experiment? | project / process | answered | no | S2-59 A: "Shall I run it?"; S2-61 A: "your OK to run the question-model experiment"; S2-67 A: "Shall I start with step 1?"; S2-69 A: "I'd run the R1 experiment. Shall I?" |
| Q75 | How should Phrone be built for the real world? (compound) | project / architecture | open (proposals 030–034 not approved) | no | S2-62 O: "think deeploy how it should be built for real world?"; S2-63 A: "Shall I write this up as `docs/architecture/v1-blueprint.md`" |
| Q75a | Do project decisions live in git as Markdown, or in a custom hash chain? | project / storage | open | no | S2-63 A: "Project decisions live in git as Markdown" |
| Q75b | Is v1 a CLI + Claude Code plugin, or a desktop app? | project / form factor | open | no | S2-63 A: "v1 form factor is CLI + Claude Code plugin." |
| Q75c | When does capture run? | project / capture | open | no | S2-63 A: "Capture runs after the session (SessionEnd)" |
| Q75d | One ledger, or a project ledger plus a personal one? | project / storage | open | no | S2-63 A: "Two ledgers: project (shared) and personal (private)." |
| Q75e | What is the north-star metric? | project / metrics | open | no | S2-63 A: "Re-litigation rate is the north-star metric." |
| Q76 | Does the current design still include the decision chain? | project / record model | answered (A: yes in design, not in docs) | no | S2-64 O: "are we still talking baout chain of decsions?"; S2-66 O: "is this covered" |
| Q77 | Should the need be derived from first principles before designing? | project / method | answered | no | S2-68 O: "think from teh first principles the need itself? and then design?" |

## 2. same_as groups (more than one instance)

- **Q27 transport:** S2-1, S2-3, S2-4, S2-18, S2-19. All ask the same gRPC-vs-HTTP choice for the same local API. S2-18 came after the mining and training features were added ("in this case"), but A treated it as the same question and gave the same answer.
- **Q28 principle activation:** S2-3, S2-4. The owner quoted the question back and answered it.
- **Q29 raw vs typed:** S2-3, S2-4. Verbatim repeat; the owner added a request for pros and cons.
- **Q25 team principals:** S1-29, S2-25, S2-35. The same open schema question, raised when multi-principal was added and put to the owner twice.
- **Q26 name:** S1-37, S2-47, S2-48, S2-49. Same naming question for the same project: first delegated, then confirmed, reopened and settled.
- **Q35 dataset recipients:** S2-11, S2-13, S2-25, S2-35. The same open question carried forward.
- **Q49 / Q50 / Q51 / Q52:** S2-25 and S2-35 each. The same open-question table, re-listed with nearly identical wording.
- **Q55 review delivery:** S2-25, S2-35. Both offer the brief or private link.
- **Q64 prompts as signal:** S2-41, S2-57. Experiment 1's question, restated in A's reconstructed tree.
- **Q65 extraction from chats:** S2-43, S2-57, S2-65. Three wordings of experiment 2's question.
- **Q68 v1 scope:** S2-41, S2-47, S2-57. The same scope decision: deferred, proposed, then restated.
- **Q72 question-answer chain:** S2-56, S2-66. Verbatim repeat by the owner.
- **Q74 run R1:** S2-59, S2-61, S2-67, S2-69. The same experiment, requested four times.
- **Q76 chain still included:** S2-64, S2-66 ("is this covered"). Both ask whether the blueprint dropped the chain.
- **Q1 library worth building:** S1-8 O and S1-8 G. The owner's opening ask and Grok's closing "which would you own" ask the same thing.

**Deliberately not merged:**
- "May I run it?" (S2-43, Q66), "May I run it?" (S2-45, Q67) and "Shall I run it?" (S2-59, Q74) have nearly the same wording but refer to different experiments.
- Q2 (domain of a library) and Q8 (payments wedge for the trace library) have different scopes.
- Q71 (do links exist?), Q72 (should decisions be a question-answer chain?) and Q76 (is the chain still in the design?) are related but ask different things.
- Q41 (dogfood provider) and Q42 (product-wide LLM modes) are different.
- Q20 (survival to 2030) and Q21 (app vs infrastructure) are different.
- Q54 (which files) and Q55 (how delivered) are different.

## 3. part_of trees

```
Q1  library worth building
 └─ Q5  most adoption potential            (owner evaluating Grok's candidates)

Q13 view/filter, add, delete from UI
 ├─ Q13a view/filter
 ├─ Q13b add
 └─ Q13c delete

Q29 raw events vs typed calls
 └─ Q30 what makes it robust

Q36 mine + validate + compile
 ├─ Q36a scan codebase
 ├─ Q36b validation
 ├─ Q36c compile to tool artifacts
 └─ Q36d provide for training   (overlaps Q33)

Q42 depend on cloud LLM vs local / no-LLM
 ├─ Q43 what extraction and mining mean
 ├─ Q44 API cost
 ├─ Q45 local vs cloud pros/cons
 └─ Q46 which features need an LLM   (asked next, S2-28; A cites it as a part at S2-59)

Q57 how to proceed after the red team (option a has 4 steps)
 ├─ Q58 pause freeze / prove first
 ├─ Q64 run exp 1 (do prompts carry signal?)
 ├─ Q59–Q63 record the fixes
 └─ Q68 decide scope after exps 1–2

Q71 linked and traceable
 ├─ Q71a linked to each other
 └─ Q71b traceable

Q73 how to store questions
 ├─ Q73a many wordings
 └─ Q73b one question = several

Q75 real-world build (A's 5 proposals, S2-63 §9)
 ├─ Q75a project decisions in git
 ├─ Q75b CLI + plugin vs desktop app
 ├─ Q75c capture timing
 ├─ Q75d two ledgers
 └─ Q75e north-star metric
```

## 4. Decisions

Numbers in brackets are the project's own decision numbers where the conversation states them. Findings are listed first so that decisions can assume them.

**Findings (not owner decisions)**

| id | result | answers | evidence |
|---|---|---|---|
| E1 | Permission prompts: about 5 real owner decisions a week, so experiment fails | Q64 | S2-43 |
| E2 | Labelled transcript: 20/20 decisions recovered, 0 wrong | Q65 | S2-45 |
| E2b | Unlabelled transcript: pass; also found the decision log mixes owner and A judgment | Q65 | S2-47 |

**Decisions**

| id | answer (one line) | answers | assumes | raises | origin | supersedes / reverses | evidence |
|---|---|---|---|---|---|---|---|
| D1 | Not tied to the payments domain | Q2 | – | – | owner_initiated | – | S1-8 |
| D2 | Rust | Q3 | – | – | owner_approved_proposal (picked G's option) | – | S1-8 |
| D3 | Goal: open-source tool with adoption potential | Q4 | – | – | owner_approved_proposal (picked G's option) | – | S1-8 |
| D4 | Generic, not a payments wedge [001] | Q8 | – | – | owner_initiated | – | S1-12 |
| D5 | Build a self-growing engine that infers how the owner decides in a given circumstance [002] | Q9 | – | Q10 | owner_initiated | – | S1-12 |
| D6 | End goal: ship the engine to the public [003] | Q10 | D5 | – | owner_initiated | – | S1-14 |
| D7 | Every user action and config must be doable from a UI [004 requirement] | Q11 | D6 | Q12, Q13 | owner_initiated | – | S1-16 |
| D8 | Rust daemon + Tauri desktop UI [004 stack] | Q12 | D7, D2 | – | owner_approved_proposal (proposed S1-17) | – (open Q75b would revise it) | S2-48 |
| D9 | View/filter, add and delete decisions from the UI [005 requirement] | Q13 | D7 | Q14 | owner_initiated | – | S1-18 |
| D10 | Append-only events; delete as exclude / retract / forget [005 mechanism] | Q14 | D9 | – | owner_approved_proposal (proposed S1-19) | – | S2-48 |
| D11 | Make the folder a git repo | Q16 | – | – | owner_approved_proposal | – | S1-30 |
| D12 | Do the competitor survey next | Q17 | – | – | owner_approved_proposal | – | S1-22 |
| D13 | Reuse in-toto / DSSE / Ed25519 envelopes [006] | Q18 | – | – | owner_approved_proposal (A wrote it S1-23; confirmed later) | – | S2-48 |
| D14 | The trace layer is not the differentiator; the engine is the bet [006] | Q19 | – | – | owner_approved_proposal | – | S2-48 |
| D15 | Embeddable infrastructure that others plug into their agents and products, including for business [007] | Q21 | – | Q22, Q23, Q24 | owner_initiated | – | S1-28 |
| D16 | Apache-2.0 [007 consequence] | Q22 | D15 | – | owner_approved_proposal (proposed S1-29) | – | S2-48 |
| D17 | Multi-principal from v0 [007 consequence] | Q23 | D15 | Q25 | owner_approved_proposal (proposed S1-29) | – | S2-48 |
| D18 | SDKs first-class, in Phase 1 [007 consequence] | Q24 | D15 | – | owner_approved_proposal (proposed S1-29) | timing partly superseded by D51 | S2-48 |
| D19 | Engine-proposed principles stay inactive until accepted [009] | Q28 | – | – | owner_approved_proposal | – | S2-4 |
| D20 | Use the domain reasonfrom.com [008] | Q31 | – | Q69 | owner_initiated (overrode A's phrone.dev, S2-3) | – | S2-4 |
| D21 | HTTP+JSON, one operation catalog, gRPC only as a later binding [010] | Q27 | D8, D15 (cited: Tauri webview, embedders) | – | owner_approved_proposal | – | S2-20 |
| D22 | Typed calls only for adapters and embedders; raw events for a short-lived importer role; one validator [011] | Q29, Q30 | D15 | – | owner_approved_proposal | – | S2-20 |
| D23 | Training models on recorded decisions must be possible | Q33 | – | Q34, Q38 | owner_initiated | – | S2-10 |
| D24 | Training data is a consented, filtered, signed projection, not a raw dump [012] | Q34 | D23, D10 (excluded/forgotten items must stay out) | Q35 | owner_approved_proposal | – | S2-20 |
| D25 | Scan codebases into decisions, validate them, compile them to tool artifacts and use them for training [013 idea] | Q36 | D23 | Q37, Q38 | owner_initiated | – | S2-12 |
| D26 | Mined candidates count for nothing until confirmed; principle kind decides the artifact; writes need diff approval [013 design] | Q36b, Q36c | D25, D19 ("same rule as decision 009", S2-13) | – | owner_approved_proposal | – | S2-20 |
| D27 | No schema version bump before the first release; edit v0 in place | Q40 | – | – | owner_initiated (turned down A's proposal) | – | S2-20 |
| D28 | LLM modes per job: none / local / cloud / hybrid [014] | Q42 | – | Q47 | owner_approved_proposal (local option first suggested by the owner, S2-26) | – | S2-34 |
| D29 | Default local or none; cloud opt-in with cost preview and spending cap [014] | Q47 | D28 | – | owner_approved_proposal | – | S2-34 |
| D30 | `decide()` never calls an LLM; an LLM is needed only for prose mining, extraction and skills; works with no LLM [014] | Q46 | D28 | – | owner_approved_proposal | – | S2-34 |
| D31 | Dogfood with Claude Sonnet via Batch, then compare against a local model [014] | Q41 | D28 | – | owner_approved_proposal | – | S2-34 |
| D32 | Semantic data lives in derived, rebuildable local indexes, not the source of truth; forget purges them; phased P1–P3 [015] | Q48 | D10 (forget) | – | owner_approved_proposal | – | S2-34 |
| D33 | One principal per record plus a delegation link [016] | Q25 | D17 | – | owner_approved_proposal | – | S2-36 |
| D34 | Hypotheticals start at half weight [017] | Q49 | – | – | owner_approved_proposal | – | S2-36 |
| D35 | Repos the owner doesn't own are context only [018] | Q50 | D26 | – | owner_approved_proposal | – | S2-36 |
| D36 | Inferred stakes may only make things safer [019] | Q51 | – | – | owner_approved_proposal | – | S2-36 |
| D37 | Datasets go to the owner, or to embedders for their own customers with consent [020] | Q35 | D24, D15 | – | owner_approved_proposal | – (completes D24) | S2-36 |
| D38 | Defer Tracekit / TRACE interop [021] | Q52 | – | – | owner_approved_proposal | – | S2-36 |
| D39 | Register later; keep it as one open item | Q53 | D20 | – | owner_initiated | – | S2-36 |
| D40 | The owner shares the review docs himself (as a zip); no brief, no private link | Q55 | – | – | owner_initiated | – | S2-36, S2-38 |
| D41 | Red-team the whole idea with a fresh sub-agent | Q56 | – | Q57 | owner_initiated | – | S2-40 |
| D42 | Option (a): pause the schema, run exp 1, record the fixes, decide scope after the experiments | Q57 | D41 | Q64, Q68 | owner_approved_proposal | – | S2-42 |
| D43 | Decisions open only on PermissionRequest, AskUserQuestion and plan approval [022] | Q59 | D42 | – | owner_approved_proposal | – | S2-42 |
| D44 | Engine-acted outcomes are never evidence [023] | Q60 | D42 | – | owner_approved_proposal | – | S2-42 |
| D45 | Silence is "unknown", not a weak deny [024] | Q61 | D42 | – | owner_approved_proposal | – | S2-42 |
| D46 | Shell principles match a parsed single command, not a regex [025] | Q62 | D42 | – | owner_approved_proposal | – | S2-42 |
| D47 | The agent is an attacker on the same machine; integrity claim downgraded [026] | Q63 | D42 | – | owner_approved_proposal | – | S2-42 |
| D48 | Pause the JSON Schema freeze; prove the idea first (Phase 0.5) [027] | Q58 | D42 | – | owner_approved_proposal | – | S2-42 |
| D49 | Run experiment 2 | Q66 | E1 | – | owner_approved_proposal | – | S2-44 |
| D50 | Run experiment 2b | Q67 | E2 | – | owner_approved_proposal | – | S2-46 |
| D51 | v1 is the judgment ledger; act/ask, SDKs, embedders, training, most compilers and the indexes deferred; every decision tagged with its origin [028] | Q68 | D42, E1, E2, E2b | – | owner_approved_proposal | partly supersedes the timing of D18, and defers D24/D37, most of D25/D26, the vector and graph parts of D32, and the platform side of D15 ("deferred, not deleted") | S2-48 |
| D52 | Keep the name Phrone [029] | Q26 | – | – | owner_approved_proposal (A's S1-38 pick, kept over A's new ReasonFrom recommendation) | – (confirms the S1-38 delegated pick) | S2-50 |
| D53 | Rebuild the review zip before the threat model | Q70 | – | – | owner_approved_proposal | – | S2-52 |
| D54 | Write the first-principles foundations doc as the anchor | Q77 | – | – | owner_approved_proposal | – | S2-70 |
| D55 | Run the question-chain (R1) experiment | Q74 | – | – | owner_approved_proposal | – | S2-70 |

E2b raised the re-confirmation items Q12, Q14, Q18, Q19, Q22–Q24 and Q26 (S2-47, "Confirm or reject the decisions I made on your behalf"). Those confirmations are D8, D10, D13, D14 and D16–D18.

## 5. Main chain

```
Q1 Which library is worth building? (S1-8, Grok thread)
 ├─ Q2 → D1 not payments · Q3 → D2 Rust · Q4 → D3 open-source adoption
 ├─ Q5 / Q6 / Q7 → Grok: verifiable decision/effect trace (no explicit owner pick)
 └─ Q9 What are we building? (S1-10) → A: trace library; A asks Q8
     ├─ Q8 generic or payments? → D4 generic
     └─ D5 (owner reframe) a self-growing decision engine
         └─ Q10 own workflows first or public? → D6 ship publicly
             └─ Q11* how do users reach it? → D7 everything from the UI
                 ├─ Q12 stack → D8 Rust daemon + Tauri   (confirmed S2-48)
                 └─ Q13 view/add/delete → D9
                     └─ Q14 how, with append-only? → D10 exclude/retract/forget   (confirmed S2-48)
         [process: Q15 resume workflow · Q16 → D11 git · Q17 → D12 survey]
         [survey → Q18 → D13 reuse standards · Q19 → D14 trace isn't the moat]
         Q20 survive to 2030? → A: durability rule (not approved)
          └─ owner pushback → Q21* → D15 embeddable infrastructure
              ├─ Q22 → D16 Apache-2.0
              ├─ Q23 → D17 multi-principal → Q25 → D33 one principal + delegation
              ├─ Q24 → D18 SDKs first-class
              ├─ Q27 transport (asked 4×) → D21 HTTP+JSON   (also assumes D8)
              ├─ Q29 raw vs typed (+Q30) → D22 typed only + importer
              └─ Q32 embedder proof for human_explicit   (OPEN)
         Q26 name (S1-37, delegated to A: Phrone) ··· reopened S2-48 → D52 Phrone
         Q28 → D19 proposed principles inactive
         Q31* → D20 reasonfrom.com → Q69 is it yours?   (OPEN) ; Q53* → D39 register later

Q33 training (owner) → D23
 └─ Q34 dump or what? → D24 consented projection → Q35 → D37 owner or embedder + consent
Q36 mine + compile (owner) → D25
 ├─ Q36b/c → D26 zero weight until confirmed; kind → artifact   (assumes D19)
 │    └─ Q50 → D35 other repos are context only
 ├─ Q37 part of the engine? → A: one engine
 └─ Q38 design impact? / Q39 still design? → A: yes, contracts change
      └─ Q40 bump to v0.1? → D27 no bump before release
Q42 cloud LLM or local? (owner; parts Q43–Q46)
 ├─ D28 modes none/local/cloud/hybrid → Q47 default? → D29 local-first
 ├─ Q46 which features need an LLM? → D30 decide() never uses an LLM
 └─ Q41 dogfood provider → D31 Sonnet + Batch
Q48 store semantically? (owner) → D32 derived indexes
[S2-36 bulk approval: Q49 → D34 · Q51 → D36 · Q52 → D38]
[review: Q54 files · Q55 → D40 owner shares the zip]

Q56* red team (owner) → D41
 └─ Q57 how to proceed? → D42 option (a)
     ├─ Q58 → D48 prove first · Q59–Q63 → D43–D47 fixes
     ├─ Q64 do prompts carry signal? → E1 no
     │   └─ Q65 can chats yield decisions? → Q66 → D49 → E2 yes (easy case)
     │                                      → Q67 → D50 → E2b yes (hard case); log mixes judgment
     │        └─ E2b → reconfirm Q12, Q14, Q18, Q19, Q22–24 → D8, D10, D13, D14, D16–18 ; Q26 → D52
     └─ Q68 v1 scope? → D51 judgment ledger first   (assumes E1, E2, E2b)
          ┊ (follows in time; no stated dependency)
          ├─ Q70 → D53 zip first
          ├─ Q71 linked & traceable? (OPEN; A proposes typed links)
          │   └─ Q72 question→answer→next-question chain? (OPEN, owner idea)
          │       └─ Q73 how to store questions? (OPEN; Q73a wordings, Q73b decomposition)
          │           └─ Q74 run R1? → D55
          ├─ Q75 real-world build? (OPEN; Q75a–e proposals; Q75b would revise D7/D8)
          │   └─ Q76 still the chain? → A: yes; move it to build step 1
          └─ Q77 first principles? → D54 foundations doc (+ D55 run R1)

* = inferred question
```

## 6. Where I was unsure

1. **S2-20, "I am okay wothout decisions on 010-013".** A read "wothout" as "with". D21, D22, D24, D26 and D27's context all rest on that reading. The owner never objected later, but the approval itself is ambiguous.
2. **Grok-thread decisions D1–D3** sit inside a pasted external conversation. The origin labels for D2/D3 (picked from options) come only from how the text looks, like UI option labels. Q1 has no explicit owner answer.
3. **Origin of D4 (generic) and D6 (public).** A offered both options, so they could be called owner_approved_proposal. I chose owner_initiated because the owner went against A's lean (payments, at S1-9) and reframed the goal.
4. **D7 assumes D6** rests only on "as an end user once it is installed" (S1-16). It is a weak link.
5. **Q27 merge.** S2-18 ("in this case") was asked after new features changed the context. Same scope and meaning, so merged, but it could be read as a re-check under new conditions.
6. **D21 assumes D8:** the rationale cites the Tauri webview, but D8 was only confirmed later (S2-48).
7. **D28 origin.** The local-only option came from the owner's question at S2-26, but A designed the modes. Labelled approved_proposal with a note.
8. **D44 and D46 details.** The 5% random-ask and "void approval if scripts changed" were added by A after the approval at S2-42 (flagged at S2-45). They are not part of what the owner approved.
9. **D51 supersedes** only in part, and only as timing or deferral. I did not link D51 → raises Q26 or Q71. A said the name "should suit the new scope" and the links question is "in v1 scope", but the owner gave no reason, so these are shown only as following in time.
10. **D52 origin.** Phrone was A's S1-38 pick under delegation. The S1-38 choice is not counted as an owner decision, and neither is A's "name stays Phrone" inside 008 (S2-5).
11. **Q15 and Q20 have no owner decision.** The /resume and /checkpoint workflow was adopted by use, not approved. The durability rule was written down by A and partly disputed by the owner.
12. **D54** approves writing the foundations doc, not necessarily its conclusions (for example "core product is recall + revisit" at S2-69).
13. **S2-66** repeats S2-56 verbatim and adds "is this covered", so it is mapped to both Q72 and Q76.
14. **Q42 decomposition** uses the parts visible in the owner's S2-26 and S2-28. A's own decomposition at S2-59 differs (features, cost, local quality, what leaves the machine).
15. **Q36d** (mined data for training) overlaps Q33–Q35. Not merged, because it is a sub-ask inside a different compound question.
16. **Not modelled:**
    - S2-32 "what's your recommendation", a meta request covering Q42 and Q48.
    - The owner's presentation preference at S2-8.
    - "Keep Phase 1 small" (S2-17). A proposed it; the owner never addressed it explicitly.
    - Commit and registration approvals other than D39.
17. **Findings E1, E2 and E2b** are used as `assumes` targets even though they are not owner decisions. A treats them as "earlier answers" in its own tree at S2-57 and S2-65.

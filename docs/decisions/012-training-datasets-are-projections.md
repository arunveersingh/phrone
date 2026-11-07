# 012 — Training data is a consented, signed projection, never a raw dump

**Date:** 2026-11-07
**Origin:** use case owner-initiated ("if someone wants to train the models…"); projection design owner-approved proposal

## Context
Owners and embedders will want to train or fine-tune models on recorded decisions. A raw dump would include engine and platform decisions as labels, resurrect excluded or forgotten data, have the wrong shape for training, and leave no lineage.

## Decision
- A dataset is produced by replaying the chain through always-on filters: owner consent (`training_policy.set`, default **off**), one principal, not excluded / retracted / forgotten, only human choices as labels.
- Projections: `sft`, `preference` (overrides are the strongest pairs), `classification`, `eval` (held-out).
- Each export writes JSONL plus a manifest signed with the owner key (head hash, filters, Merkle root of included events, counts by provenance, recipient) and appends `dataset.exported`.
- Trained models are registered (`model.registered`) and may plug back in as a policy plugin, scored by calibration and behind the autonomy gate.
- Forgetting a decision removes it from future exports and flags datasets and models that contained it. Trained weights cannot be un-trained, and the UI says so.

## Consequences
- Schema gains events 6.17–6.19; API gains `training.*`, `datasets.*`, `models.register`.
- Recipients settled in decision 020: owner, or embedders for their own principals with consent.

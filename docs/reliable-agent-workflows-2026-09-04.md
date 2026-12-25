# Reliable local agent workflows — completed implementation plan

2026-09-04 [USER][CODE][TOOL]. The user-authorized four-stage plan is implemented.
Independent Codex review: GO, zero unresolved P0/P1/P2. All acceptance gates passed
within the stated local trusted-host scope.

| Stage | Result |
|---|---|
|1. Source, permissions, recovery|Dirty-owner safety capture, frozen projections/revisions, valid namespace groups, owner-only verification, journaled application, locked backup, verified explicit upgrade|
|2. Coding directories|Executable flags, explicit unversioned-output exclusions, unified diffs, bounded independent text merge and explicit conflicts|
|3. Agent interface|Versioned JSON and typed exits, scoped tokens, durable request/continuation replay, work discovery/refresh/close, input-bound resolution|
|4. Acceptance|43 Rust tests, five original workflows, protocol/process/legacy suites, real coding workers, independent review and reconciled docs|

## Proof receipts

- [Qualification report](evidence/2026-09-04-reliable-agent-workflows/REPORT.md)
- [Hashes and gate counts](evidence/2026-09-04-reliable-agent-workflows/receipt.json)
- [Final independent review](../reviews/codex/2026-09-04-reliable-agent-workflows-final.md)
- [Product commands](../README.md), [technical contract](../TECHNICAL.md),
  [threat model](../THREAT_MODEL.md), [progress](../PROGRESS.md)

Process evidence includes 35 real SIGKILLs and injected ENOSPC, plus 4 interrupted
upgrades. Actual concurrent and sequential coding workers built in excluded
target directories, inspected JSON, saved and replayed requests. Real-source
conflicts, owner edits, permission refresh and interrupted save were exercised.
No unresolved conflict or user intervention remained in final dogfood.

## Preserved constraints

Research input is unchanged. All historical source bytes remain protected. The
live NTV source store was not upgraded or saved by this milestone. No source-tree
Git, hosted publication, permanent history deletion or live game-project use.
Evidence is retained under docs/evidence; scratch copies remain under
/tmp/ntv-implementation-20260904 and /tmp/ntv-real-agent-dogfood-t7xsoxn9.

## Limits and future work

Qualifies local trusted-host application semantics. Pause external writers during
materialization. Textual merging does not establish semantic correctness; injected
write failures and process kills do not establish physical disk/power resilience.
Production isolation, hostile-user defense, broad human UX, remote collaboration,
MCP, complete Git history interchange and empty-directory history are deferred.
Older executable metadata remains unknown and materializes non-executable.

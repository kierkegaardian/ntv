# Improvement from observed runs

This skill is maintained from actual NTV use. It is not an autonomous authority
to change permissions, repository policy or software behavior.

## When a run teaches something

1. Distinguish a documentation mismatch, missing skill guidance, product defect,
   environment problem and denied action. A denial is not automatically a defect.
2. Preserve a minimal redacted receipt in the project's existing evidence area:
   date, selected binary hash/capabilities, intended action, command pattern,
   observed exit/error, expected behavior and a reproducible fixture or report.
   Do not store secret bytes, access credentials or raw private-file content.
3. For a guidance correction covered by this skill-maintenance request, edit the
   smallest relevant paragraph or command row in the canonical skill source.
   Add a general rule only when the observation supports that generalization.
   If the right behavior is uncertain, retain it as an unresolved observation
   in the task evidence; do not teach it as established behavior.
4. Forward-test changed guidance in a disposable project/store using the actual
   CLI. Check preserved bytes, role boundaries, resulting JSON and retry behavior
   relevant to the correction. Never test upgrades or recovery by mutating a
   live store without existing authorization for that action.
5. Validate the skill structure with the skill-creator validator when available.
   Follow applicable review rules for changes to authorization, safety or agent
   governance. Already-authorized maintenance need not ask for permission again;
   a new privileged action requires its own task authorization.
6. Replace superseded advice rather than accumulating contradictory exceptions.
   Link a compact receipt from the project's progress/continuity record. Keep
   durable instructions here and evidence in its existing project location.

For a product defect, report or fix it only within the authorized code task,
add the required regression, and update this skill after behavior is verified.
Model/provider changes alone are not evidence that a rule should change.

## Initial verified lessons

- 2026-09-18: Owner inspection must bypass ordinary discovery to avoid resuming
  pending saves or archive cleanup. `usage` counts local file lengths separately
  from catalog references. `check-backup` verifies embedded packs without access
  to their original external paths. Select the source binary explicitly until a
  separate installation is authorized. Evidence: the operational visibility
  milestone's Rust regressions and retained CLI/skill workflow trial.

- 2026-09-04: A completed save request replays without capturing later edits.
Retain the same UUID and exact arguments after a lost response; do not replace
an expectation to force a retry. Evidence: NTV qualification protocol/process
suites and `docs/evidence/2026-09-04-reliable-agent-workflows/REPORT.md`.

- 2026-09-04: Newly allowed paths are not available in an old delivered projection
until owner refresh. Absence must not become deletion. A model switch does not
refresh permissions or authorize changing principals. Evidence: the same report's
permission/refresh regressions.

- 2026-09-04: Build output stays outside version history only when exclusions are
explicitly configured first. A clean status with `target/` present was exercised
by real coding workers. Evidence: the report's `dogfood/` receipts.

- 2026-09-05: Session handoff keeps saved proposals and experiments separate;
  revoked execution retries are denied. Correct incompatible issuance options by
  owner cancellation and a new request, preserving history and revocation.
- 2026-09-05: Literal `src` covers a subtree; `src/**` is not glob syntax. Decode
  read results from bytes_base 64 before byte comparisons. Exact-file grants permit
  existing edits; creating undelivered prefixes requires parent namespace authority.
  Evidence: `docs/evidence/2026-09-05-task-sessions/REPORT.md` and its 53-command
  independent skill forward trial.

- 2026-09-05: Installation must allow switching to a verified retained binary even
  if the selected binary is corrupt or unreadable; do not execute the damaged
  version to authorize rollback. `doctor` leaves prepared operations untouched,
  while ordinary discovery can resume them. Preserve custom `NTV_DATA_DIR` when
  moving from a temporary binary to the installed CLI. Proof harnesses reject
  protected ancestors before any CLI discovery. Evidence:
  `docs/evidence/2026-09-05-local-release/REPORT.md` and its diagnostic, installer,
  isolation, coding and restore receipts.

- 2026-09-05: Archive verification checks active local content and catalog integrity,
  not disconnected pack availability; native backups require the needed packs.
  When cancelling a pending external deletion, use `archive-delete-cancel` directly
  before ordinary discovery, which can resume the already-authorized deletion.
  Repeated archives have independent state/path segments, including absence.
  Evidence: `docs/evidence/2026-09-05-history-archive/REPORT.md`, checked-in archive
  suites, and `reviews/codex/2026-09-05-archive-final.md`.

These are tested workflow lessons, not proof of production isolation or a claim
that NTV is easier than Git. For usability claims, measure comparable tasks:
success, unintended changes, commands/retries, recovery time and interventions.

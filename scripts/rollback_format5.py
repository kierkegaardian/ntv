#!/usr/bin/env python3
"""Roll one project back from store format 5 (NTV 0.7.0) to its pre-upgrade
format 4 backup, for use with retained NTV 0.6.9. No file is deleted.

Run it while nothing else uses the project (editors and agents stopped).
Every phase is recorded (fsynced) in EVIDENCE/rollback.json; on any failure
the script stops and names the phase and the exact kept paths.

 1. Checks, all read-only: inputs outside the store and project; no pending
    recovery (0.7.0 `doctor`); the new binary restores the pre-upgrade bundle
    on scratch paths and the old one recovers and verifies it; a final 0.7.0 native backup of the format 5 history
    (`backup --pre-upgrade`; holds the store lock).
 2. Freeze: rename the store, then the project folder, aside
    (`<name>.format5-<time>`; nothing inside them changes). No NTV command
    can use the project after the store rename; nothing writes to the
    original folder path after the folder rename.
 3. Inventory the frozen folder (folders with modes, files with SHA-256 and
    mode, link targets; `.ntv` excluded) and copy it into EVIDENCE.
 4. `restore-backup` the pre-upgrade bundle at the original store path (the
    registry entry already names it) with the new binary, since the old one
    cannot read backups made by 0.10.0 or newer; the store stays format 4.
    With the old binary: `recover` the project into its original folder.
 5. Reconcile: entries the restored save has but the folder did not (or
    has as another kind) move to EVIDENCE/displaced/, folders it did not
    have are removed once empty, then the copy is put back. The whole
    namespace, and the frozen folder, must equal the inventory before the
    one 0.6.9 save (a receipt when nothing tracked differs), and again after
    it, with `verify` and a clean `status`. Every move is a no-replace rename.

History made after the upgrade is not in the restored history: its last file
contents survive as the rollback save; earlier post-upgrade saves, undo
steps, attachments and work records survive only in the kept store and
EVIDENCE/format5-final.ntvb (readable by 0.7.0). Agent access must be issued
again (as after any native restore). Activating the old binary is a separate
step (`ntv-setup --activate`); this script takes explicit binary paths.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import uuid

from rollback_support import (checkpoint, fsync_dir, inside, inventory, make_dirs,
                              rename_no_replace, within, write_private)


class Stop(Exception):
    pass


class Run:
    def __init__(self, args, paths):
        self.args, self.paths, self.log, self.phase = args, paths, [], "checks"
        self.renamed = []
        self.notes = {}
        self.env = {**os.environ, "NTV_DATA_DIR": str(args.data_dir)}

    def ntv(self, binary, *args, cwd, env=None, ok=(0,)):
        result = subprocess.run([str(binary), "--json", *map(str, args)], cwd=cwd,
                                env=env or self.env, capture_output=True, text=True, timeout=3600)
        try:
            reply = json.loads(result.stdout)
        except ValueError:
            reply = {"stdout": result.stdout}
        self.log.append({"phase": self.phase, "binary": str(binary), "args": list(map(str, args)),
                         "exit": result.returncode, "error": reply.get("error")})
        if result.returncode not in ok:
            raise Stop(f"{Path(binary).name} {' '.join(map(str, args))}: exit "
                       f"{result.returncode}: {result.stderr.strip()} {reply.get('error')}")
        return reply

    def enter(self, phase):
        self.phase = phase
        self.record({"result": "running"})
        # Tests only: pause after recording a phase (NTV_ROLLBACK_PAUSE_AT=prefix).
        pause = os.environ.get("NTV_ROLLBACK_PAUSE_AT")
        if pause and phase.startswith(pause):
            ready = self.args.evidence / "paused"
            ready.write_text(phase)
            while ready.exists():
                time.sleep(0.05)

    def record(self, extra):
        """Replaces `rollback.json` atomically (the previous receipt stays
        until the new one is durable)."""
        folder = self.args.evidence
        data = json.dumps({"phase": self.phase, "paths": self.paths, "renamed": self.renamed,
                           "steps": self.log, **self.notes, **extra}, indent=1) + "\n"
        temporary = folder / ".rollback.json.tmp"
        temporary.unlink(missing_ok=True)
        write_private(temporary, data.encode())
        os.replace(temporary, folder / "rollback.json")
        fsync_dir(folder)

    def rename(self, source, target):
        """Write-ahead: the intent is durable before the rename, which is made
        durable (parent folder fsynced) before it is marked done."""
        entry = {"from": str(source), "to": str(target), "state": "pending"}
        number = len(self.renamed)
        checkpoint(f"before-intent-{number}")
        self.renamed.append(entry)
        self.record({"result": "running"})
        checkpoint(f"before-rename-{number}")
        rename_no_replace(source, target)
        checkpoint(f"after-rename-{number}")
        for folder in {source.parent, target.parent}:
            fsync_dir(folder)
        entry["state"] = "done"
        self.record({"result": "running"})
        checkpoint(f"after-done-{number}")


SAVE_INTENT = "rollback to NTV 0.6.9: files as they were under 0.7.0"


def roll_back(run, args, project, store, project_id, kept_store, kept_project):
    evidence = args.evidence
    doctor = run.ntv(args.new, "doctor", cwd=project)
    if any(c.get("code") == "RECOVERY_PENDING" for c in doctor["data"].get("checks", [])):
        raise Stop("recovery is pending; run ntv admin resume with 0.7.0 first")
    status = run.ntv(args.new, "status", cwd=project, ok=(0, 1))
    if status.get("outcome") != "completed" or status["data"].get("incomplete"):
        # Neither release can save such entries (for example a link that is
        # not ignored): resolve them first; nothing has changed yet.
        raise Stop("the project has entries NTV cannot save (see `ntv status`, for example a "
                   "link); move them out or ignore them, then run the rollback again")
    trial = evidence / "backup-trial"
    make_dirs(trial)
    env = {**run.env, "NTV_DATA_DIR": str(trial / "data")}
    # Request IDs for the five changes, recorded durably before any
    # runs: an uncertain step is retried with its recorded ID (and a project
    # rolled back before keeps the earlier recovery's records, which an
    # ID-less recovery would match).
    ids = {k: str(uuid.uuid4())
           for k in ("trial_restore", "trial_recover", "restore", "recover", "save")}
    run.notes["request_ids"] = ids
    run.record({"result": "running"})
    run.ntv(args.new, "--request-id", ids["trial_restore"], "restore-backup", args.backup,
            "--store", trial / "store", cwd=trial, env=env)
    run.ntv(args.old, "--request-id", ids["trial_recover"], "recover", project_id, "--to",
            trial / "view", cwd=trial, env=env)
    run.ntv(args.old, "verify", cwd=trial / "view", env=env)
    run.ntv(args.new, "backup", "--pre-upgrade", "--output", evidence / "format5-final.ntvb",
            cwd=project)

    run.enter("freeze: renaming the store and project folder aside")
    run.rename(store, kept_store)
    run.rename(project, kept_project)

    run.enter("copy: inventory and copy of the frozen folder")
    current = inventory(kept_project)
    copy = evidence / "current-files"
    shutil.copytree(kept_project, copy, symlinks=True,
                    ignore=lambda d, n: [".ntv"] if Path(d) == kept_project else [])
    if inventory(copy) != current:
        raise Stop("the copy of the frozen folder does not match it")
    write_private(evidence / "current-files.json", (json.dumps(current, indent=1) + "\n").encode())

    run.enter("restore: pre-upgrade history at the original paths")
    run.ntv(args.new, "--request-id", ids["restore"], "restore-backup", args.backup,
            "--store", store, cwd=evidence)
    run.ntv(args.old, "--request-id", ids["recover"], "recover", project_id, "--to", project,
            cwd=evidence)

    run.enter("reconcile: current files back into the restored folder")
    displaced = evidence / "displaced"
    restored = inventory(project)
    kind = lambda listing, p: listing.get(p, [None])[0]  # noqa: E731
    conflicting = [p for p in restored if p != "." and kind(restored, p) != kind(current, p)]
    moves = sorted(p for p in conflicting if restored[p][0] != "folder")
    folders = sorted((p for p in conflicting if restored[p][0] == "folder"),
                     key=lambda p: p.count("/"), reverse=True)
    # The plan is durable first; each move is a recorded write-ahead rename.
    run.notes["reconcile"] = {"displace": moves, "remove_empty": folders}
    run.record({"result": "running"})
    for relative in moves:
        target = displaced / relative
        make_dirs(target.parent)
        run.rename(project / relative, target)
    for relative in folders:
        try:
            (project / relative).rmdir()
        except OSError as error:
            raise Stop(f"restored folder {relative} is not empty: {error}") from error
    shutil.copytree(copy, project, symlinks=True, dirs_exist_ok=True)

    def unchanged(when):
        if inventory(project) != current:
            raise Stop(f"{when}: the project differs from the frozen folder")
        if inventory(kept_project) != current:
            raise Stop(f"{when}: the frozen folder changed (something wrote to it)")

    unchanged("before saving")
    run.enter("save: one 0.6.9 save of the current files")
    # Always: with no tracked difference 0.6.9 records an unchanged-save receipt.
    run.ntv(args.old, "--request-id", ids["save"], "save", SAVE_INTENT, cwd=project)
    run.enter("check")
    run.ntv(args.old, "verify", cwd=project)
    if run.ntv(args.old, "status", cwd=project)["data"].get("changes"):
        raise Stop("files still differ from the rollback save")
    unchanged("after saving")
    return {"entries": len(current), "unsaved_before": status["data"].get("changes", []),
            "displaced": sorted(inventory(displaced)) if displaced.exists() else []}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--new", type=Path, required=True, help="NTV 0.7.0 binary")
    parser.add_argument("--old", type=Path, required=True, help="retained NTV 0.6.9 binary")
    parser.add_argument("--project", type=Path, required=True, help="owner project directory")
    parser.add_argument("--data-dir", type=Path, required=True, help="the project's NTV_DATA_DIR")
    parser.add_argument("--backup", type=Path, required=True, help="pre-upgrade format 4 bundle")
    parser.add_argument("--evidence", type=Path, required=True, help="new, empty folder")
    args = parser.parse_args()
    # Every input resolved once, strictly, and used only in that form
    # (review round 9): subprocesses run in several folders.
    try:
        for name in ("new", "old", "backup", "data_dir"):
            setattr(args, name, getattr(args, name).resolve(strict=True))
    except OSError as error:
        sys.exit(f"rollback stopped before any change: {error}")
    for binary in (args.new, args.old):
        if not binary.is_file() or not os.access(binary, os.X_OK):
            sys.exit(f"rollback stopped before any change: {binary} is not an executable file")
    if not args.backup.is_file() or not args.data_dir.is_dir():
        sys.exit("rollback stopped before any change: --backup must be a file, --data-dir a folder")
    project = args.project.resolve(strict=True)
    locator = json.loads((project / ".ntv").read_text())
    store, project_id = Path(locator["store_path"]).resolve(), locator["project_id"]
    # NTV_ROLLBACK_STAMP: tests only, to name the kept paths in advance.
    stamp = os.environ.get("NTV_ROLLBACK_STAMP") or time.strftime("%Y%m%dT%H%M%S")
    kept_store = store.with_name(f"{store.name}.format5-{stamp}")
    kept_project = project.with_name(f"{project.name}.format5-{stamp}")
    args.evidence = args.evidence.resolve()
    inputs = [args.evidence, args.backup, args.data_dir, args.new, args.old]
    moved = (project, store, kept_store, kept_project)
    # An input inside a moved path would move with it; an ancestor (such as
    # the data folder holding `stores/<id>`) is fine (review round 11).
    if any(within(i, m) for i in inputs for m in moved) or inside(project, store):
        sys.exit("rollback stopped before any change: the evidence folder, backup, data folder "
                 "and binaries must be outside the project, its store and their kept names")
    if kept_store.exists() or kept_project.exists() or args.evidence.exists():
        sys.exit("rollback stopped before any change: a kept name or the evidence folder exists")
    make_dirs(args.evidence)
    paths = {"project": str(project), "store": str(store), "kept_store": str(kept_store),
             "kept_project": str(kept_project)}
    run = Run(args, paths)
    try:
        result = roll_back(run, args, project, store, project_id, kept_store, kept_project)
    except Exception as error:  # any failure: record where everything is, then stop
        run.record({"result": "failed", "reason": str(error), "nothing_deleted": True,
                    "to_undo": "for each entry in `renamed`, last first: if `state` is "
                               "pending, look at which of `from` and `to` exists (the rename "
                               "may or may not have happened); where `to` holds it, move "
                               "anything now at `from` aside, then rename `to` back to `from`"})
        sys.exit(f"rollback stopped in phase '{run.phase}': {error}; see "
                 f"{args.evidence / 'rollback.json'}")
    run.phase = "complete"
    run.record({"result": "complete", **result})
    print(json.dumps({"result": "complete", "entries": result["entries"], **paths}))
    return 0


if __name__ == "__main__":
    sys.exit(main())

"""Failure regressions for disposable adoption execution."""
from __future__ import annotations
import json
from pathlib import Path
import uuid
from adoption_execution_support import Case, fingerprint


def edges(suite):
    arguments(suite)
    corruption(suite)
    substitutions(suite)
    races(suite)
    registry_growth(suite)
    publication_growth(suite)
    publication_bindings(suite)


def arguments(suite):
    c = Case(suite, "arguments")
    c.run(*c.args, code=2, unchanged=True)
    c.run(*c.args, "--request-id", c.id, "--expected-version", "v-invalid", code=2, unchanged=True)
    for path in ["../source", "a//b", "a/./b", "a/", "a\\b"]:
        args = list(c.args); args[1] = path
        c.run(*args, "--request-id", c.id, code=1, unchanged=True)
    c.execute(extra={"NTV_TEST_FAILPOINT": "adopt_receipt_written"}, code=5)
    for flag, value in [("--plan", "0" * 64), ("--preserved-copy", c.base / "different"),
                        ("--store", c.base / "different-store"), ("--exclude", "different")]:
        args = list(c.args); args[args.index(flag) + 1] = value
        # Copy existence is validated before the receipt, but never publishes.
        c.run(*args, "--request-id", c.id, code=1, unchanged=True)
    c.execute()
    # Destination aliases must have the same error irrespective of their target binding.
    errors = []
    for name, destination in [("alias-bound", c.root), ("alias-plain", c.copy)]:
        alias = c.base / name; alias.symlink_to(destination, target_is_directory=True)
        args = list(c.args); args[args.index("--preserved-copy") + 1] = alias
        errors.append(c.run(*args, "--request-id", c.id, code=1, unchanged=True)["error"])
    assert errors[0] == errors[1]
    ordinary = Case(suite, "ordinary-action")
    ordinary.run("start", "--store", ordinary.store, "--exclude", "runtime", "--request-id", ordinary.id,
        cwd=ordinary.root, extra={"NTV_TEST_FAILPOINT": "start_store_published"}, code=5)
    ordinary.execute(code=1, unchanged=True)


def corruption(suite):
    for index, relative in enumerate(["state.json", "policies/current.json", "project.json", "view", "locator", "registry", "head-version", "transaction-version"]):
        c = Case(suite, f"corrupt-current-{index}")
        c.execute(extra={"NTV_TEST_FAILPOINT": "start_locator_updated"}, code=5)
        _, record = c.receipt()
        if relative == "view":
            path = c.store / "views" / (record["locator"]["view_id"] + ".json")
        elif relative == "locator": path = c.root / ".ntv"
        elif relative == "registry": path = Path(c.env["NTV_DATA_DIR"]) / "registry.json"
        elif relative.endswith("-version"): path = c.store / "state.json"
        else: path = c.store / relative
        original = path.read_bytes()
        if relative.endswith("-version"):
            value = json.loads(original)
            value["head_version"] = 999
            if relative == "transaction-version":
                value["head_version"] = 2
                view = c.store / "views" / (record["locator"]["view_id"] + ".json")
                view_original = view.read_bytes()
                locator_original = (c.root / ".ntv").read_bytes()
                v = json.loads(view_original); v["version"] = 2; view.write_text(json.dumps(v))
                v = json.loads(locator_original); v["view_version"] = 2; (c.root / ".ntv").write_text(json.dumps(v))
            path.write_text(json.dumps(value))
        else: path.write_bytes(b"invalid metadata")
        c.execute(code=1, unchanged=True)
        if relative == "transaction-version":
            view.write_bytes(view_original); (c.root / ".ntv").write_bytes(locator_original)
        path.write_bytes(original)
        # Sparse growth tests pre-validation limits without hashing 1GiB fixtures.
        with path.open("r+b") as file: file.truncate(1024 * 1024 * 1024)
        c.execute(code=1)
        assert path.stat().st_size == 1024 * 1024 * 1024
        path.write_bytes(original)
        c.execute()
    for index, kind in enumerate(["different", "huge", "link"]):
        c = Case(suite, f"locator-temporary-{index}")
        c.execute(extra={"NTV_TEST_FAILPOINT": "adopt_locator_temporary_written"}, code=5)
        _, record = c.receipt()
        path = c.root / record["adoption"]["locator_temporary"]
        original = path.read_bytes()
        if kind == "link":
            path.rename(c.base / "retained-temp")
            path.symlink_to(c.base / "retained-temp")
        elif kind == "huge":
            with path.open("r+b") as file: file.truncate(1024 * 1024 * 1024)
        else: path.write_bytes(b"unexpected")
        c.execute(code=5 if kind == "different" else 1)
        assert not (c.root / ".ntv").exists()
        if kind == "link": path.unlink()  # Only the explicit disposable substituted link.
        path.write_bytes(original)
        c.execute()


def substitutions(suite):
    for index, kind in enumerate(["copy-bytes", "copy-root", "source-root", "store-root", "data-root", "private-mode", "receipt-path"]):
        c = Case(suite, f"substitution-{index}")
        c.execute(extra={"NTV_TEST_FAILPOINT": "start_store_published"}, code=5)
        receipt_path, record = c.receipt()
        if kind == "copy-bytes": (c.copy / "runtime/secret.fixture").write_text("different fake bytes")
        elif kind == "private-mode": c.copy.chmod(0o755)
        elif kind == "receipt-path":
            record["temporary"] = str(c.base / "different-temporary")
            receipt_path.write_text(json.dumps(record))
        else:
            path = {"copy-root": c.copy, "source-root": c.root, "store-root": c.store,
                    "data-root": Path(c.env["NTV_DATA_DIR"])}[kind]
            path.rename(path.with_name(path.name + "-retained"))
            path.mkdir(mode=0o700)
            if kind == "data-root":
                # Preserve the original receipt bytes while replacing just its root identity.
                import shutil
                shutil.copytree(path.with_name(path.name + "-retained") / "bootstrap", path / "bootstrap")
        code = 4 if kind in ("copy-root", "source-root", "store-root", "data-root") else 1
        if kind == "copy-root": code = 1
        c.execute(code=code, unchanged=True)
        assert not (c.root / ".ntv").exists()


def races(suite):
    for index, kind in enumerate(["source", "copy", "grow", "prepared-manifest"]):
        c = Case(suite, f"race-{index}")
        process, resume = c.pause("adopt_before_input_recheck")
        if kind == "prepared-manifest":
            manifest, = list(c.base.glob(".ntv-init-*/manifests/*.json"))
            with manifest.open("r+b") as file: file.truncate(32 * 1024 * 1024 + 1)
        elif kind == "copy": (c.copy / "runtime/secret.fixture").write_text("changed fake preservation")
        elif kind == "grow":
            with (c.root / "file").open("r+b") as file: file.truncate(128 * 1024 * 1024 + 1)
        else: (c.root / "file").write_text("changed source")
        resume.write_text("resume")
        out, err = process.communicate(timeout=30)
        assert process.returncode in (1, 4), (out, err)
        assert not c.store.exists() and not (c.root / ".ntv").exists()
        suite.records.append({"case": c.base.name, "changed_during_preparation": kind,
                              "exit": process.returncode, "reply": json.loads(out)})


def registry_growth(suite):
    c = Case(suite, "registry-growth")
    data = Path(c.env["NTV_DATA_DIR"]); data.mkdir()
    path = data / "registry.json"
    with path.open("wb") as file: file.truncate(1024 * 1024 * 1024)
    c.execute(code=1)
    assert not c.store.exists() and not (c.root / ".ntv").exists()
    original = b'{"format":1,"projects":{}}'
    path.write_bytes(original)
    process, resume = c.pause("start_store_published")
    with path.open("r+b") as file: file.truncate(1024 * 1024 * 1024)
    resume.write_text("resume")
    out, err = process.communicate(timeout=15)
    assert process.returncode == 1, (out, err)
    assert path.stat().st_size == 1024 * 1024 * 1024 and not (c.root / ".ntv").exists()
    suite.records.append({"case": c.base.name, "registry_growth_during_publication": True,
                          "exit": process.returncode, "reply": json.loads(out)})
    path.write_bytes(original)
    c.execute()


def publication_growth(suite):
    for kind in ["project", "locator"]:
        c = Case(suite, "publication-growth-" + kind)
        if kind == "project":
            c.execute(extra={"NTV_TEST_FAILPOINT": "start_store_published"}, code=5)
            path = c.store / "project.json"; original = path.read_bytes()
            process, resume = c.pause("adopt_before_publication")
        else:
            process, resume = c.pause("start_registry_updated")
            path = c.root / ".ntv"; original = None
        with path.open("wb") as file: file.truncate(1024 * 1024 * 1024)
        resume.write_text("resume")
        out, err = process.communicate(timeout=15)
        assert process.returncode == 1, (out, err)
        assert path.stat().st_size == 1024 * 1024 * 1024
        assert not c.receipt()[1]["complete"]
        suite.records.append({"case": c.base.name, "publication_growth": kind,
                              "exit": process.returncode, "reply": json.loads(out)})
        if original is None: path.unlink()  # Only this disposable injected locator.
        else: path.write_bytes(original)
        c.execute()


def publication_bindings(suite):
    for field, value in [("store_path", "/unavailable-fake-store"), ("format", 999), ("view_version", 999)]:
        c = Case(suite, "publication-binding-" + field)
        process, resume = c.pause("start_registry_updated")
        locator = c.receipt()[1]["locator"]; locator[field] = value
        path = c.root / ".ntv"; raw = json.dumps(locator).encode(); path.write_bytes(raw)
        resume.write_text("resume")
        out, err = process.communicate(timeout=15)
        assert process.returncode == 1, (out, err)
        assert path.read_bytes() == raw and not c.receipt()[1]["complete"]
        suite.records.append({"case": c.base.name, "publication_binding": field,
                              "exit": process.returncode, "reply": json.loads(out)})
        path.unlink()  # Only this disposable injected locator, after preservation checks.
        c.execute()

#!/usr/bin/env python3
"""Storage guard regressions and an offline compile in a disposable source copy."""
from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from cargo_disk import StorageError, cargo_command, disk_directory

WRAPPER = Path(__file__).resolve().with_name("cargo_disk.py")


class StorageGuardTests(unittest.TestCase):
    def test_rejects_storage_flags(self) -> None:
        for flag in ("--target-dir", "--target-dir=/tmp/build", "--build-dir=/tmp/build",
                     "--config", "--config=build.target-dir='/tmp/build'"):
            with self.subTest(flag=flag), self.assertRaises(StorageError):
                cargo_command(["build", flag])

    def test_rejects_aliases_and_unrecognized_commands(self) -> None:
        for args in ([], ["custom-alias"], ["clean"]):
            with self.subTest(args=args), self.assertRaises(StorageError):
                cargo_command(args)

    def test_cannot_create_on_memory_filesystem_or_unknown_mount(self) -> None:
        for filesystem in ("tmpfs", "ramfs", ""):
            with self.subTest(filesystem=filesystem), patch(
                "cargo_disk.subprocess.run", return_value=subprocess.CompletedProcess(
                    [], 0, stdout=filesystem, stderr="")), patch.object(Path, "mkdir") as mkdir:
                with self.assertRaises(StorageError):
                    disk_directory(Path("/tmp/ntv-must-not-create/nested"))
                mkdir.assert_not_called()

    def test_mount_probe_failure_surfaces(self) -> None:
        with patch("cargo_disk.subprocess.run", side_effect=subprocess.CalledProcessError(1, "findmnt")):
            with self.assertRaises(subprocess.CalledProcessError):
                disk_directory(Path("/tmp/ntv-must-not-create"))

    def test_checked_paths_override_inherited_storage(self) -> None:
        with patch.dict(os.environ, {"CARGO_TARGET_DIR": "/checked/target",
                                     "CARGO_BUILD_BUILD_DIR": "/tmp/bad", "TMPDIR": "/tmp"}), patch(
            "cargo_disk.disk_directory", side_effect=lambda path: path):
            command, env = cargo_command(["test", "--offline"])
        self.assertEqual(env["CARGO_BUILD_BUILD_DIR"], "/checked/target")
        self.assertEqual(env["CARGO_TARGET_DIR"], "/checked/target")
        self.assertEqual(env["CARGO_BUILD_TARGET_DIR"], "/checked/target")
        self.assertEqual(env["TMPDIR"], str(Path.home()/".cache/ntv-build/tmp"))
        self.assertIn('build.target-dir="/checked/target"', command)
        self.assertIn('build.build-dir="/checked/target"', command)

    def test_real_tmpfs_and_symlink_rejected(self) -> None:
        filesystem = subprocess.check_output(
            ["findmnt", "-n", "-o", "FSTYPE", "-T", "/tmp"], text=True).strip()
        if filesystem != "tmpfs":
            self.skipTest("this live regression requires tmpfs /tmp")
        parent = disk_directory(Path.home()/".cache/ntv-build/guard-tests")
        with tempfile.TemporaryDirectory(dir=parent) as temporary:
            alias = Path(temporary)/"alias"
            alias.symlink_to("/tmp", target_is_directory=True)
            for destination in ("/tmp/ntv-refused-build/nested", str(alias/"ntv-refused-build")):
                result = subprocess.run([sys.executable, str(WRAPPER), "build", "--offline"],
                    env={**os.environ, "CARGO_TARGET_DIR": destination}, capture_output=True, text=True)
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertIn("must be disk-backed", result.stderr)

    def test_actual_cargo_config_override_compile_and_scratch(self) -> None:
        parent = disk_directory(Path.home()/".cache/ntv-build/guard-tests")
        with tempfile.TemporaryDirectory(dir=parent) as temporary:
            root = Path(temporary)
            source = root/"source"; source.mkdir()
            (source/"src").mkdir(); (source/".cargo").mkdir()
            (source/"Cargo.toml").write_text(
                '[package]\nname="ntv-storage-guard-probe"\nversion="0.0.0"\nedition="2021"\n')
            (source/"src/main.rs").write_text('fn main() { println!("disk-build-ok"); }\n')
            (source/"build.rs").write_text(
                'fn main() { let p = std::env::temp_dir(); '
                'assert!(!p.starts_with("/tmp")); assert!(p.ends_with("ntv-build/tmp")); }\n')
            forbidden = root/"must-not-exist"
            (source/".cargo/config.toml").write_text(
                '[build]\ntarget-dir='+json.dumps(str(forbidden))+
                '\nbuild-dir='+json.dumps(str(forbidden))+ '\n')
            target = root/"output with spaces"
            env = {**os.environ, "CARGO_TARGET_DIR": str(target), "TMPDIR": "/tmp",
                   "CARGO_BUILD_BUILD_DIR": "/tmp/ntv-refused-build"}
            def invoke(*args: str) -> subprocess.CompletedProcess[str]:
                return subprocess.run([sys.executable, str(WRAPPER), *args], cwd=source,
                    env=env, capture_output=True, text=True, timeout=60)
            metadata = invoke("metadata", "--offline", "--no-deps", "--format-version", "1")
            self.assertEqual(metadata.returncode, 0, metadata.stderr)
            self.assertEqual(json.loads(metadata.stdout)["target_directory"], str(target))
            build = invoke("run", "--offline")
            self.assertEqual(build.returncode, 0, build.stderr)
            self.assertEqual(build.stdout.strip(), "disk-build-ok")
            self.assertTrue((target/"debug/ntv-storage-guard-probe").is_file())
            self.assertFalse(forbidden.exists())
            self.assertFalse((source/"target").exists())
            failure = invoke("build", "--offline", "--package", "does-not-exist")
            self.assertEqual(failure.returncode, 101)

    def test_cargo_replaces_wrapper_process(self) -> None:
        parent = disk_directory(Path.home()/".cache/ntv-build/guard-tests")
        with tempfile.TemporaryDirectory(dir=parent) as temporary:
            root = Path(temporary)
            fake = root/"cargo"
            fake.write_text('#!/usr/bin/env python3\nimport os\nprint(os.getpid())\n')
            fake.chmod(0o700)
            env = {**os.environ, "PATH": str(root)+os.pathsep+os.environ["PATH"],
                   "CARGO_TARGET_DIR": str(root/"target")}
            with subprocess.Popen([sys.executable, str(WRAPPER), "build"], env=env,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as process:
                stdout, stderr = process.communicate(timeout=10)
                self.assertEqual(process.returncode, 0, stderr)
                self.assertEqual(int(stdout.strip()), process.pid)


if __name__ == "__main__":
    unittest.main(verbosity=2)

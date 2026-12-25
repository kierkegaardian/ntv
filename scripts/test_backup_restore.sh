#!/usr/bin/env bash
set -euo pipefail

ntv_bin=${NTV_BIN:-./target/debug/ntv}
test_root=$(mktemp -d /tmp/ntv-backup.XXXXXX)
trap 'rm -rf -- "$test_root"' EXIT
project="$test_root/project"
mkdir -p "$project/src"
printf 'alpha\n' > "$project/src/a.txt"
printf 'binary\0bytes\n' > "$project/src/b.bin"
export NTV_DATA_DIR="$test_root/original-data"
(cd "$project" && "$ntv_bin" start --store "$test_root/original-store" >/dev/null)
printf 'alpha two\n' > "$project/src/a.txt"
(cd "$project" && "$ntv_bin" save "second state" >/dev/null)
cp -a "$test_root/original-store" "$test_root/selected-store"
(cd "$project" && "$ntv_bin" backup --output "$test_root/project.ntvb" >/dev/null)

export NTV_DATA_DIR="$test_root/restored-data"
(cd "$test_root" && "$ntv_bin" restore-backup "$test_root/project.ntvb" --store "$test_root/restored-store" >/dev/null)
for directory in objects manifests snapshots; do
    diff -qr "$test_root/selected-store/$directory" "$test_root/restored-store/$directory" >/dev/null
done
python3 - "$test_root/selected-store" "$test_root/restored-store" <<'PYTEST'
from pathlib import Path
import json,sys
original,restored=map(Path,sys.argv[1:])
for source in (original/"operations").glob("*.json"):
    assert source.read_bytes()==(restored/"operations"/source.name).read_bytes()
a=json.loads((original/"state.json").read_text())
b=json.loads((restored/"state.json").read_text())
assert b["head"]==a["head"] and b["head_version"]==a["head_version"]
assert b["next_operation"]==a["next_operation"]+1
assert b["transaction_version"]==a["transaction_version"]+1
op=json.loads((restored/"operations"/f'{a["next_operation"]:020}.json').read_text())
assert op["action"]=="restore_authorization_reset"
PYTEST

printf 'native backup and byte parity: PASS\n'


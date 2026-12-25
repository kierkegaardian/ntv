#!/usr/bin/env bash
set -euo pipefail

ntv_bin=${NTV_BIN:-./target/debug/ntv}
test_root=$(mktemp -d /tmp/ntv-modes.XXXXXX)
trap 'rm -rf -- "$test_root"' EXIT
project="$test_root/project"
mkdir -p "$project/scripts"
printf '#!/bin/sh\nprintf saved\\n\n' > "$project/scripts/run.sh"
printf 'plain\n' > "$project/scripts/notes.txt"
chmod 755 "$project/scripts/run.sh"
export NTV_DATA_DIR="$test_root/data"

(cd "$project" && "$ntv_bin" start --store "$test_root/store" >/dev/null)
project_id=$(python3 - "$project/.ntv" <<'PY'
import json,sys
from pathlib import Path
print(json.loads(Path(sys.argv[1]).read_text())['project_id'])
PY
)
# Masking owner execute reproduces the old openat/mkdirat mode loss.
umask 0177
printf '#!/bin/sh\nprintf updated\\n\n' > "$project/scripts/run.sh"
chmod 700 "$project/scripts/run.sh"
(cd "$project" && "$ntv_bin" save 'updated executable script' >/dev/null)
(cd "$project" && "$ntv_bin" share scripts --with worker --read --write --principal-type agent >/dev/null)
work_output=$(cd "$project" && "$ntv_bin" work 'script edit' --with worker --name script-edit)
work_dir=$(printf '%s\n' "$work_output" | sed -n 's/^Work directory: //p')

# Format 5 restores each file's saved mode whatever the umask: notes.txt was
# saved as 644 (before umask 0177), run.sh as 700.
check_files() {
    local directory=$1
    test "$(stat -c %a "$directory/scripts/run.sh")" = 700
    test "$(stat -c %a "$directory/scripts/notes.txt")" = 644
    cmp "$project/scripts/run.sh" "$directory/scripts/run.sh"
    cmp "$project/scripts/notes.txt" "$directory/scripts/notes.txt"
    test ! -L "$directory/scripts/run.sh"
}
check_files "$work_dir"
(cd "$project" && "$ntv_bin" restore current --to "$test_root/restored" >/dev/null)
check_files "$test_root/restored"
(cd "$project" && "$ntv_bin" artifact --to "$test_root/artifact" >/dev/null)
check_files "$test_root/artifact"
(cd "$project" && "$ntv_bin" export-git "$test_root/export" >/dev/null)
check_files "$test_root/export"
test "$(git -C "$test_root/export" ls-files -s scripts/run.sh | cut -d' ' -f1)" = 100755

(cd "$project" && "$ntv_bin" backup --output "$test_root/project.ntvb" >/dev/null)
export NTV_DATA_DIR="$test_root/restore-data"
(cd "$test_root" && "$ntv_bin" restore-backup "$test_root/project.ntvb" --store "$test_root/restored-store" >/dev/null)
(cd "$test_root" && "$ntv_bin" recover "$project_id" --to "$test_root/recovered" >/dev/null)
check_files "$test_root/recovered"

# A newly encountered symlink remains inadmissible even if its target is executable.
export NTV_DATA_DIR="$test_root/data"
ln -s "$test_root/recovered/scripts/run.sh" "$project/scripts/link.sh"
if (cd "$project" && "$ntv_bin" save 'refuse symlink' >/dev/null 2>&1); then
    printf 'symlink save unexpectedly succeeded\n' >&2
    exit 1
fi
test -L "$project/scripts/link.sh"
check_files "$test_root/recovered"

printf 'executable modes across saved outputs: PASS\n'

#!/usr/bin/env bash
set -euo pipefail

ntv_bin=${NTV_BIN:-./target/debug/ntv}
test_root=$(mktemp -d /tmp/ntv-normal.XXXXXX)
trap 'rm -rf -- "$test_root"' EXIT

mkdir -p "$test_root/project"
printf 'hello\n' > "$test_root/project/note.txt"
export NTV_DATA_DIR="$test_root/data"

(cd "$test_root/project" && "$ntv_bin" start --store "$test_root/store" >/dev/null)
(cd "$test_root/project" && "$ntv_bin" save "first working version" >/dev/null)
status=$(cd "$test_root/project" && "$ntv_bin" status)

grep -Eq '^Last save: #[0-9]+ ".+" \([0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}\)$' <<<"$status"
test "$(sed -n 2p <<<"$status")" = "No unsaved changes."
test "$(wc -l <<<"$status")" -eq 2
test -f "$test_root/project/.ntv"
test ! -e "$test_root/project/objects"
test ! -e "$test_root/project/history"
test -d "$test_root/store/objects"
test "$(find "$test_root/project" -maxdepth 1 -name '.ntv*' | wc -l)" -eq 1

printf 'normal workflow: PASS\n'


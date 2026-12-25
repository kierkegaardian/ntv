#!/usr/bin/env bash
set -euo pipefail

ntv_bin=${NTV_BIN:-./target/debug/ntv}
test_root=$(mktemp -d /tmp/ntv-e2e.XXXXXX)
trap 'rm -rf -- "$test_root"' EXIT
project="$test_root/project"
mkdir -p "$project/work"
printf 'a0\n' > "$project/work/a.txt"
printf 'b0\n' > "$project/work/b.txt"
python3 - "$project/.env" "$test_root/canary.pattern" <<'PY'
import secrets
import sys
value = "NTV_FAKE_CANARY_" + secrets.token_hex(16) + "_NOT_A_CREDENTIAL"
for path in sys.argv[1:]:
    with open(path, "w", encoding="utf-8") as handle:
        handle.write(value)
PY
export NTV_DATA_DIR="$test_root/data"

(cd "$project" && "$ntv_bin" start --store "$test_root/store" >/dev/null)
(cd "$project" && "$ntv_bin" save "first working version" >/dev/null)
(cd "$project" && "$ntv_bin" share work --with coding-agent --read --write --principal-type agent >/dev/null)

one_output=$(cd "$project" && "$ntv_bin" work "compatible a" --with coding-agent --name compatible-a)
two_output=$(cd "$project" && "$ntv_bin" work "compatible b" --with coding-agent --name compatible-b)
one=$(printf '%s\n' "$one_output" | sed -n 's/^Work directory: //p')
two=$(printf '%s\n' "$two_output" | sed -n 's/^Work directory: //p')
printf 'a1\n' > "$one/work/a.txt"
printf 'b1\n' > "$two/work/b.txt"
(cd "$one" && "$ntv_bin" save "change a" >/dev/null)
(cd "$two" && "$ntv_bin" save "change b" >/dev/null)
(cd "$project" && "$ntv_bin" combine compatible-a >/dev/null)
(cd "$project" && "$ntv_bin" combine compatible-b >/dev/null)
test "$(cat "$project/work/a.txt")" = a1
test "$(cat "$project/work/b.txt")" = b1

left_output=$(cd "$project" && "$ntv_bin" work "overlap left" --with coding-agent --name overlap-left)
right_output=$(cd "$project" && "$ntv_bin" work "overlap right" --with coding-agent --name overlap-right)
left=$(printf '%s\n' "$left_output" | sed -n 's/^Work directory: //p')
right=$(printf '%s\n' "$right_output" | sed -n 's/^Work directory: //p')
printf 'left\n' > "$left/work/a.txt"
printf 'right\n' > "$right/work/a.txt"
(cd "$left" && "$ntv_bin" save "left intention" >/dev/null)
(cd "$right" && "$ntv_bin" save "right intention" >/dev/null)
(cd "$project" && "$ntv_bin" combine overlap-left >/dev/null)
set +e
conflict_output=$(cd "$project" && "$ntv_bin" combine overlap-right)
conflict_exit=$?
set -e
test "$conflict_exit" -eq 3
grep -F 'Both versions were kept.' <<<"$conflict_output" >/dev/null
test "$(cat "$project/work/a.txt")" = left
(cd "$project" && "$ntv_bin" resolve overlap-right work/a.txt --choose work >/dev/null)
(cd "$project" && "$ntv_bin" combine overlap-right >/dev/null)
test "$(cat "$project/work/a.txt")" = right

(cd "$project" && "$ntv_bin" undo --yes >/dev/null)
(cd "$project" && "$ntv_bin" restore current --to "$test_root/restored" >/dev/null)
(cd "$project" && "$ntv_bin" backup --output "$test_root/project.ntvb" >/dev/null)
(cd "$project" && "$ntv_bin" verify >/dev/null)
project_id=$(python3 - "$project/.ntv" <<'PY'
import json
import sys
with open(sys.argv[1], encoding="utf-8") as handle:
    print(json.load(handle)["project_id"])
PY
)
mv "$project" "$test_root/moved-old-view"
(cd "$test_root" && "$ntv_bin" recover "$project_id" --to "$test_root/recovered" >/dev/null)
test -f "$test_root/recovered/work/a.txt"
test -d "$test_root/store/objects"

printf 'deterministic end-to-end workflow: PASS\n'


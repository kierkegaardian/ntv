#!/usr/bin/env bash
set -euo pipefail

ntv_bin=${NTV_BIN:-./target/debug/ntv}
test_root=$(mktemp -d /tmp/ntv-policy.XXXXXX)
trap 'rm -rf -- "$test_root"' EXIT
project="$test_root/project"
mkdir -p "$project/safe"
printf 'visible text\n' > "$project/safe/note.txt"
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
(cd "$project" && "$ntv_bin" share safe --with restricted-agent --read --write --principal-type agent >/dev/null)
(cd "$project" && "$ntv_bin" capabilities restricted-agent --set inspect,save,restore,artifact,export-git >/dev/null)
cat > "$test_root/scope.json" <<'JSON'
{"format": 1, "rules": [{"path": "safe", "effect": "allow", "read": true, "write": true}], "operations": ["inspect", "save", "restore", "artifact", "export-git"]}
JSON
work_output=$(cd "$project" && "$ntv_bin" work "safe edit" --with restricted-agent --name restricted --scope-file "$test_root/scope.json")
work_dir=$(printf '%s\n' "$work_output" | sed -n 's/^Work directory: //p')
test -n "$work_dir"

list_output=$(cd "$work_dir" && "$ntv_bin" list)
search_output=$(cd "$work_dir" && "$ntv_bin" search NTV_FAKE_CANARY_)
status_output=$(cd "$work_dir" && "$ntv_bin" status)
diff_output=$(cd "$work_dir" && "$ntv_bin" diff)
history_output=$(cd "$work_dir" && "$ntv_bin" history)
read_error=$(cd "$work_dir" && "$ntv_bin" read .env 2>&1 || true)

for output in "$list_output" "$search_output" "$status_output" "$diff_output" "$history_output" "$read_error"; do
    if grep -F '.env' <<<"$output" >/dev/null; then
        printf 'unauthorized filename leaked\n' >&2
        exit 1
    fi
done
missing_error=$(cd "$work_dir" && "$ntv_bin" read no-such-file 2>&1 || true)
test "$read_error" = "$missing_error"
test "$(head -n 1 <<<"$read_error")" = "ntv: that is not available here"

(cd "$work_dir" && "$ntv_bin" restore current --to "$test_root/restored" >/dev/null)
(cd "$work_dir" && "$ntv_bin" artifact --to "$test_root/artifact" >/dev/null)
(cd "$work_dir" && "$ntv_bin" export-git "$test_root/git" >/dev/null)
for root in "$work_dir" "$test_root/restored" "$test_root/artifact" "$test_root/git"; do
    test ! -e "$root/.env"
    if grep -R -l -a -F -f "$test_root/canary.pattern" "$root" >/dev/null 2>&1; then
        printf 'unauthorized canary bytes leaked\n' >&2
        exit 1
    fi
done
if (cd "$work_dir" && "$ntv_bin" backup --output "$test_root/denied.ntvb" >/dev/null 2>&1); then
    printf 'restricted backup unexpectedly succeeded\n' >&2
    exit 1
fi
if (cd "$work_dir" && "$ntv_bin" share . --with restricted-agent --read >/dev/null 2>&1); then
    printf 'restricted self-grant unexpectedly succeeded\n' >&2
    exit 1
fi

printf 'unauthorized-view leakage: PASS\n'


#!/usr/bin/env bash
set -euo pipefail

ntv_bin=${NTV_BIN:-./target/debug/ntv}
test_root=$(mktemp -d /tmp/ntv-git-edge.XXXXXX)
trap 'rm -rf -- "$test_root"' EXIT
project="$test_root/project"
mkdir -p "$project/public"
printf 'published\n' > "$project/public/readme.txt"
printf 'must bypass ignore\n' > "$project/public/.ignored-name"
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
(cd "$project" && "$ntv_bin" share public --with exporter --read --principal-type agent >/dev/null)
(cd "$project" && "$ntv_bin" capabilities exporter --set inspect,save,export-git >/dev/null)
cat > "$test_root/scope.json" <<'JSON'
{"format": 1, "rules": [{"path": "public", "effect": "allow", "read": true, "write": false}], "operations": ["inspect", "save", "export-git"]}
JSON
work_output=$(cd "$project" && "$ntv_bin" work "authorized export" --with exporter --name export-view --scope-file "$test_root/scope.json")
work_dir=$(printf '%s\n' "$work_output" | sed -n 's/^Work directory: //p')

mkdir "$test_root/hooks"
printf '#!/bin/sh\ntouch %q\n' "$test_root/hook-ran" > "$test_root/hooks/pre-commit"
chmod 700 "$test_root/hooks/pre-commit"
printf '.ignored-name\n' > "$test_root/global-ignore"
printf '[core]\n    hooksPath = %s\n    excludesFile = %s\n' \
    "$test_root/hooks" "$test_root/global-ignore" > "$test_root/global-gitconfig"
export GIT_CONFIG_GLOBAL="$test_root/global-gitconfig"

(cd "$work_dir" && "$ntv_bin" export-git "$test_root/export" >/dev/null)
test -d "$test_root/export/.git"
test -f "$test_root/export/public/.ignored-name"
test ! -e "$test_root/export/.ntv"
test ! -e "$test_root/export/.env"
test ! -e "$test_root/hook-ran"
git -C "$test_root/export" fsck --no-dangling >/dev/null
git -C "$test_root/export" ls-files --error-unmatch public/.ignored-name >/dev/null
if git -C "$test_root/export" grep -l -F -f "$test_root/canary.pattern" >/dev/null 2>&1; then
    printf 'Git export contains unauthorized canary bytes\n' >&2
    exit 1
fi

printf 'Git export leakage and usability: PASS\n'

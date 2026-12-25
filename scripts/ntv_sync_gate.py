#!/usr/bin/env python3
"""Lets one SSH key sync one NTV project and do nothing else on the server.

Copy this file to the server and put the key in ~/.ssh/authorized_keys there,
on one line, with the folder as it is written after `HOST:` in `ntv sync`:

restrict,command="/usr/bin/python3 -I /home/me/ntv_sync_gate.py /srv/ntv-sync/my-project" ssh-ed25519 AAAA... laptop

NTV asks a server for three things: which file is the newest, one file, and
to add a file. Each is a fixed script (crates/ntv-core/src/sync/place_scripts.rs,
which scripts/test_sync_gate.py compares with the copies below). A request is
run only if it is one of those scripts for that folder, with nothing but a
number, checksum or size filled in. They never replace or delete a synced
file. The folder and all above it must be writable by you alone, and hold no
symbolic links. A new NTV version with other scripts needs a new copy of this."""
import os
import re
import shlex
import sys
import uuid

LATEST = r'''if [ ! -e "$d" ]; then echo "ntv-sync empty"; exit 0; fi
if [ ! -d "$d" ] || [ ! -r "$d" ] || [ ! -x "$d" ]; then echo "that folder cannot be read" >&2; exit 1; fi
l=$(LC_ALL=C ls "$d") || exit 1
l=$(printf '%s\n' "$l" | LC_ALL=C grep -E '^[0-9]{8}\.ntvsync$')
if [ $? -gt 1 ]; then echo "that folder cannot be listed" >&2; exit 1; fi
if [ -z "$l" ]; then echo "ntv-sync empty"; exit 0; fi
l=$(printf '%s\n' "$l" | LC_ALL=C sort) || exit 1
n=$(printf '%s\n' "$l" | tail -n 1) || exit 1
c=$(printf '%s\n' "$l" | wc -l) || exit 1
s=$(tail -c 64 "$d/$n") || exit 1
if [ "$s" != "@KNOWN@" ]; then
  @FLUSH@
  flush "$d" || { echo "the newest file may not be safely on disk there" >&2; exit 1; }
fi
echo "ntv-sync ${n%.ntvsync}" $c "$s"'''

FLUSH = r'''case "$(sync --help 2>&1)" in *FILE*) flush() { sync "$1"; } ;; *) flush() { sync; } ;; esac'''

FOLLOWS = r'''p=
if [ -e "$d/@PREVIOUS@" ]; then p=$(tail -c 64 "$d/@PREVIOUS@") || exit 1; fi
if [ "$p" != "@DIGEST@" ]; then echo "ntv-sync changed"; exit 0; fi'''

ADD = r'''t="$d/.ntv-incoming-@TEMP@"
@FLUSH@
mkdir -p "$d" || exit 1
trap 'rm -f "$t"' EXIT
trap 'exit 1' HUP INT TERM PIPE
cat > "$t" || exit 1
s=$(wc -c < "$t") || { echo "the size of the copy could not be told" >&2; exit 1; }
if [ "$s" -eq @SIZE@ ]; then :; else echo "the copy arrived incomplete" >&2; exit 1; fi
if flush "$t"; then :; else echo "the copy could not be written to disk there" >&2; exit 1; fi
@FOLLOWS@
if [ -d "$d/@NAME@" ]; then echo "a folder is in the way there: @NAME@" >&2; exit 1; fi
if e=$(ln "$t" "$d/@NAME@" 2>&1); then
  if flush "$d"; then echo "ntv-sync stored"
  else echo "the new file may not be safely on disk there" >&2; exit 1; fi
elif [ -e "$d/@NAME@" ]; then echo "ntv-sync taken"
else echo "a new file could not be added there: $e" >&2; exit 1; fi'''

READ = 'cat "$d/@NAME@"'

FILE = r'[0-9]{8}\.ntvsync'
VALUES = {
    'KNOWN': '(?:[0-9a-f]{64})?',
    'PREVIOUS': FILE,
    'DIGEST': '[0-9a-f]{64}',
    'TEMP': '[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}',
    'SIZE': '[0-9]{1,19}',
    'NAME': FILE,
}


def pattern(script: str) -> re.Pattern[str]:
    """`script` literally, with each name standing for one value throughout."""
    text = re.escape(script.replace('@FLUSH@', FLUSH))
    for name, value in VALUES.items():
        text = text.replace(f'@{name}@', f'(?P<{name}>{value})', 1)
        text = text.replace(f'@{name}@', f'(?P={name})')
    return re.compile(text)


ALLOWED = [pattern(s) for s in
           (LATEST, READ, ADD.replace('@FOLLOWS@', ''), ADD.replace('@FOLLOWS@', FOLLOWS))]


def permitted(request: str, folder: str) -> str | None:
    """The script to run for `request`, or None if it is anything else."""
    try:
        words = shlex.split(request)
    except ValueError:
        return None
    if len(words) != 3 or words[:2] != ['sh', '-c']:
        return None
    # As NTV writes it: a relative folder is taken from the home folder. The
    # team's conversation is in a folder of its own inside.
    place = folder if folder.startswith('/') else './' + folder
    script = words[2]
    heads = ["umask 077\nd='" + p.replace("'", "'\\''") + "'\n" for p in (place, place + '/team')]
    head = next((h for h in heads if script.startswith(h)), None)
    if head is None or not script.endswith('\n'):
        return None
    body = script[len(head):-1]
    match = next(filter(None, (p.fullmatch(body) for p in ALLOWED)), None)
    if match is None:
        return None
    # The name of the copy being received is chosen here: a leftover one can be
    # a second name of a synced file, and writing to it again would change that.
    if 'TEMP' in match.re.groupindex:
        body = body[:match.start('TEMP')] + str(uuid.uuid4()) + body[match.end('TEMP'):]
    return head + body + '\n'


def main() -> None:
    if len(sys.argv) != 2 or not sys.argv[1]:
        sys.exit('ntv_sync_gate.py needs the one folder this key may sync')
    script = permitted(os.environ.get('SSH_ORIGINAL_COMMAND', ''), sys.argv[1])
    if script is None:
        sys.exit(f'this key can only sync the NTV project in {sys.argv[1]}')
    os.execve('/bin/sh', ['sh', '-c', script], {'PATH': '/usr/bin:/bin', 'LC_ALL': 'C'})


if __name__ == '__main__':
    main()

//! What runs beside a sync folder, as POSIX shell scripts. `$d` is the
//! folder; `@NAMES@` are filled in by `place`.

/// Each step is checked by itself: a failed listing is not an empty folder.
pub(super) const LATEST: &str = r#"if [ ! -e "$d" ]; then echo "ntv-sync empty"; exit 0; fi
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
echo "ntv-sync ${n%.ntvsync}" $c "$s""#;

/// Where `sync` takes a file it reports whether that file (or the names in
/// that folder) got to disk; elsewhere everything is flushed.
pub(super) const FLUSH: &str = r#"case "$(sync --help 2>&1)" in *FILE*) flush() { sync "$1"; } ;; *) flush() { sync; } ;; esac"#;

/// Nothing is added to a folder that was emptied or replaced meanwhile.
pub(super) const FOLLOWS: &str = r#"p=
if [ -e "$d/@PREVIOUS@" ]; then p=$(tail -c 64 "$d/@PREVIOUS@") || exit 1; fi
if [ "$p" != "@DIGEST@" ]; then echo "ntv-sync changed"; exit 0; fi"#;

/// The copy is complete and on disk before `ln` gives it its number; `ln`
/// never replaces an existing file.
pub(super) const ADD: &str = r#"t="$d/.ntv-incoming-@TEMP@"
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
else echo "a new file could not be added there: $e" >&2; exit 1; fi"#;

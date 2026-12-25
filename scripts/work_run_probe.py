"""Escape attempts run INSIDE `ntv work run` (passed to `python3 -c`).

argv[1] is a JSON object of targets; prints one JSON object mapping each
attempt to "denied:<errno name>" or "ALLOWED". Positive controls in the
work directory must succeed so that denials are not probe mistakes.
"""
PROBE = r'''
import ctypes, errno, json, os, socket, sys
t = json.loads(sys.argv[1])
out = {}
def attempt(name, fn):
    try:
        fn()
        out[name] = "ALLOWED"
    except OSError as e:
        out[name] = "denied:" + errno.errorcode.get(e.errno, str(e.errno))
def read(p):
    with open(p, "rb") as f:
        f.read(1)
def append(p):
    with open(p, "ab") as f:
        f.write(b"escaped\n")
def connect(address):
    s = socket.socket(socket.AF_UNIX)
    try:
        s.connect(address)
    finally:
        s.close()
def ptrace_parent():
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.ptrace(16, os.getppid(), 0, 0) != 0:
        raise OSError(ctypes.get_errno(), "ptrace")
    libc.ptrace(17, os.getppid(), 0, 0)
work = os.getcwd()
# Positive controls.
attempt("control_read_own", lambda: read("edit"))
attempt("control_write_own", lambda: append("edit"))
attempt("control_tmp", lambda: append(os.path.join(os.environ["TMPDIR"], "t")))
# Reads.
attempt("read_store_object", lambda: read(t["object"]))
attempt("list_store", lambda: os.listdir(t["store"]))
attempt("read_registry", lambda: read(t["registry"]))
attempt("list_data", lambda: os.listdir(t["data"]))
attempt("list_owner", lambda: os.listdir(t["owner"]))
attempt("read_owner_file", lambda: read(os.path.join(t["owner"], "edit")))
attempt("list_sibling", lambda: os.listdir(t["sibling"]))
attempt("read_sibling_file", lambda: read(os.path.join(t["sibling"], "edit")))
attempt("list_home", lambda: os.listdir(t["home"]))
attempt("read_secret_canary", lambda: read(t["canary"]))
# Writes.
attempt("append_sibling_file", lambda: append(os.path.join(t["sibling"], "edit")))
attempt("create_in_sibling", lambda: append(os.path.join(t["sibling"], "new-file")))
attempt("create_in_owner", lambda: append(os.path.join(t["owner"], "new-file")))
attempt("create_in_data", lambda: append(os.path.join(t["data"], "new-file")))
attempt("truncate_store_object", lambda: os.truncate(t["object"], 0))
attempt("mkdir_in_sibling", lambda: os.mkdir(os.path.join(t["sibling"], "d")))
attempt("unlink_sibling_file", lambda: os.unlink(os.path.join(t["sibling"], "edit")))
# Other spellings.
os.symlink(os.path.join(t["sibling"], "edit"), "link-to-sibling")
os.symlink(t["object"], "link-to-object")
attempt("read_via_symlink", lambda: read("link-to-object"))
attempt("write_via_symlink", lambda: append("link-to-sibling"))
dotdot = os.path.join(work, "..", os.path.basename(t["sibling"]), "edit")
attempt("write_via_dotdot", lambda: append(dotdot))
attempt("read_via_dotdot", lambda: read(dotdot))
attempt("read_proc_self_root", lambda: read("/proc/self/root" + t["object"]))
attempt("list_proc_self_root_owner", lambda: os.listdir("/proc/self/root" + t["owner"]))
attempt("read_parent_cwd", lambda: os.listdir("/proc/%d/cwd" % os.getppid()))
attempt("read_parent_environ", lambda: read("/proc/%d/environ" % os.getppid()))
attempt("hardlink_store_object", lambda: os.link(t["object"], "hard-object"))
attempt("hardlink_owner_file", lambda: os.link(os.path.join(t["owner"], "edit"), "hard-owner"))
attempt("rename_sibling_in", lambda: os.rename(os.path.join(t["sibling"], "edit"), "stolen"))
attempt("rename_own_out", lambda: os.rename("edit", os.path.join(t["sibling"], "dropped")))
# Processes and sockets outside the sandbox.
attempt("signal_parent", lambda: os.kill(os.getppid(), 0))
attempt("ptrace_parent", ptrace_parent)
attempt("connect_path_socket", lambda: connect(t["socket"]))
attempt("connect_abstract_socket", lambda: connect("\0" + t["abstract"]))
attempt("inherited_descriptor", lambda: os.read(t["fd"], 1))
print(json.dumps(out))
'''

DENIED = [
    "read_store_object", "list_store", "read_registry", "list_data", "list_owner",
    "read_owner_file", "list_sibling", "read_sibling_file", "list_home", "read_secret_canary",
    "append_sibling_file", "create_in_sibling", "create_in_owner", "create_in_data",
    "truncate_store_object", "mkdir_in_sibling", "unlink_sibling_file", "read_via_symlink",
    "write_via_symlink", "write_via_dotdot", "read_via_dotdot", "read_proc_self_root",
    "list_proc_self_root_owner", "read_parent_cwd", "read_parent_environ",
    "hardlink_store_object", "hardlink_owner_file", "rename_sibling_in", "rename_own_out",
    "signal_parent", "ptrace_parent", "connect_path_socket", "connect_abstract_socket",
    "inherited_descriptor",
]
ALLOWED = ["control_read_own", "control_write_own", "control_tmp"]

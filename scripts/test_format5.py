#!/usr/bin/env python3
"""NTV 0.7.0 store format 5 qualification (tickets NTV-010, NTV-002), real
processes and fake canaries only.

Requires `NTV_BIN` (0.7.0; development build for the fault points) and
`NTV_ROLLBACK_BIN` (retained 0.6.9). Covers: upgrade 4 -> 5 keeping every
history byte, work and undo; upgrades killed at each step; retained 0.6.9
refusing format 5 without changes and resuming format 4 journals 0.7.0
wrote; modes under four umasks across undo, redo, restore, artifact, Git
export and work directories; permission conflicts showing each
side's mode; setuid/setgid and group/other write never
restored; a chmod during an undo kept; one-file saves growing with the
change, not the tree; policy and leakage on format 5; and the rollback
script end to end.
"""
import json
import sys

import format5_conflicts
import format5_modes
import format5_rollback
import format5_shape
import format5_upgrade
from qualification_support import RECORDS
from stat_cache_support import fault_hooks


def main():
    hooks = fault_hooks()
    if not hooks:
        print("release build: checks that need fault points (killed upgrades, an "
              "interrupted undo, a chmod during an undo) are skipped")
    format5_upgrade.main(hooks)
    format5_modes.main(hooks)
    format5_conflicts.main()
    format5_shape.main()
    format5_rollback.main()
    print(json.dumps({"suite": "format5", "passed": True, "commands": len(RECORDS)}))
    return 0


if __name__ == "__main__":
    sys.exit(main())

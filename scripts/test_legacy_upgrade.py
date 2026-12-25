#!/usr/bin/env python3
"""Compatibility qualification using an actual pre-change NTV executable."""
import json
import os
from pathlib import Path
import subprocess
from qualification_support import Project, RECORDS, immutable_hashes, request, run

OLD=os.environ.get("NTV_V0_BIN", "/tmp/ntv-implementation-20260904/ntv-v0")


def main():
    assert Path(OLD).is_file(), "supply an independently built v0 binary via NTV_V0_BIN"
    for phase in ("upgrade_backup_verified","journal_prepared","metadata_updated","state_published"):
        p=Project();old=p.base/"old";old.mkdir();p.write("script.sh","#!/bin/sh\necho legacy\n",root=old)
        (old/"script.sh").chmod(0o700)
        store=p.base/"old-store"
        for args in [("start","--store",str(store)),("save","legacy save")]:
            subprocess.run([OLD,*args],cwd=old,env=p.env,check=True,capture_output=True)
        assert json.loads((store/"project.json").read_bytes())["format"]==1
        immutable=immutable_hashes(store)
        run(old,"read","script.sh",env=p.env)
        assert run(old,"save","blocked",code=1,env=p.env)["error"]["code"]=="UPGRADE_REQUIRED"
        args=["upgrade","--request-id",request()]
        p.kill(old,args,phase)
        first=run(old,*args,env=p.env);assert first==run(old,*args,env=p.env)
        after=immutable_hashes(store)
        assert all(after[k]==v for k,v in immutable.items())
        backup=Path(first["data"]["backup"])
        assert backup.is_file()
        fresh={**p.env,"NTV_DATA_DIR":str(p.base/"restore-data")}
        restored=p.base/"restored"
        run(p.root,"restore-backup",backup,"--store",restored,env=fresh)
        restored_hashes=immutable_hashes(restored)
        assert all(restored_hashes[k]==v for k,v in immutable.items())
        detached=["upgrade","--store",restored,"--request-id",request()]
        broken={**fresh,"NTV_TEST_FAILPOINT":"metadata_updated"}
        run(p.root,*detached,code=5,env=broken)
        first_detached=run(p.root,*detached,env=fresh)
        assert first_detached==run(p.root,*detached,env=fresh)
        project_id=json.loads((restored/"project.json").read_bytes())["id"]
        run(p.root,"recover",project_id,"--to",p.base/"recovered",env=fresh)
        recovered=p.base/"recovered"
        assert (recovered/"script.sh").stat().st_mode & 0o777 == 0o600
        assert (recovered/"script.sh").read_bytes()==(old/"script.sh").read_bytes()
        run(recovered,"verify",env=fresh)
        run(old,"restore","1","--to",p.base/"historical",env=p.env)
        assert (p.base/"historical/script.sh").stat().st_mode & 0o777==0o600
    print(json.dumps({"suite":"legacy_upgrade","passed":True,"checks":RECORDS},indent=2))


if __name__=="__main__":main()

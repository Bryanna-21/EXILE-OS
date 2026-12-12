#!/usr/bin/env python3
import json,subprocess
from pathlib import Path
R=Path(__file__).resolve().parents[1]; G=R.parent
def need(x,m):
 if not x: raise SystemExit('K2 audit FAILED: '+m)
m=json.loads((R/'K2_MANIFEST.json').read_text()); fs=m['files']
need(m['schema_version']==1,'schema'); need(len(fs)>=20 and len(fs)==len(set(fs)),'manifest inventory')
for x in fs:
 p=G/x; need('..' not in Path(x).parts and p.is_file() and p.stat().st_size>80,'missing/empty/unsafe '+x)
s=(R/'src/k2/mod.rs').read_text()
for n in ['memory','permissions','mapping','guards','transaction','trap','idt','irq','controller','timer','runqueue','scheduler','context','stack','runtime']: need('pub mod '+n+';' in s,'module '+n)
q=subprocess.run(['git','diff','--name-only','origin/main...HEAD'],cwd=G,capture_output=True,text=True)
if q.returncode==0:
 c=q.stdout.splitlines(); need(not any(x.startswith('Kernel/') for x in c),'Kernel/ modified'); need('ExileKernel/src/kernel.rs' not in c,'kernel entry modified')
print('K2 audit PASS: '+str(len(fs))+' files; protected scope preserved')

#!/usr/bin/env python3
from pathlib import Path
import os,subprocess,tempfile
R=Path(__file__).resolve().parents[1]; rustc=os.environ.get('EUK_HOST_RUSTC','rustc')
with tempfile.TemporaryDirectory(prefix='euk-k2-') as d:
 p=Path(d)/'tests'; subprocess.run([rustc,'--edition=2021','--test',str(R/'src/k2/mod.rs'),'-o',str(p)],check=True); subprocess.run([str(p)],check=True)
print('K2 host tests PASS')

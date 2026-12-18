#!/usr/bin/env python3
"""K6 manifest/source boundary audit; file presence is not runtime acceptance."""
import json
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
def load(name):
 p=ROOT/name
 if not p.is_file(): raise SystemExit(f"K6 audit: missing {p}")
 return json.loads(p.read_text(encoding="utf-8"))
def main():
 names=["K2_MEMORY_MANIFEST.json","K2_RUNTIME_MANIFEST.json","K3_MANIFEST.json","K4_MANIFEST.json","K5_MANIFEST.json","K6_MANIFEST.json"]
 ms={n:load(n) for n in names}
 for n,m in ms.items():
  if not isinstance(m,dict) or not m.get("milestone"): raise SystemExit(f"K6 audit: malformed {n}")
 k=ms["K6_MANIFEST.json"]
 if any(k.get(x) is not False for x in ("activation_authorized","default_boot_path_changed","kernel_directory_changed")): raise SystemExit("K6 audit: unsafe activation/protected-path policy")
 if not (ROOT/"src/k6/mod.rs").is_file(): raise SystemExit("K6 audit: gate source missing")
 kernel=(ROOT/"src/kernel.rs").read_text(); build=(ROOT/"scripts/build.py").read_text()
 if "#[cfg(euk_k6)]" not in kernel or "mod k6;" not in kernel or "--k6" not in build or "euk_k6" not in build: raise SystemExit("K6 audit: opt-in build graph missing")
 for name in ("K3","K4","K-SERVICE","K5"):
  if k["predecessor_acceptance"][name]["accepted"] is not False: raise SystemExit(f"K6 audit: {name} falsely accepted")
 print("K6 source/manifest boundary audit: PASS")
 print("K6 activation: DENIED (predecessor/runtime evidence incomplete)")
if __name__=="__main__": main()

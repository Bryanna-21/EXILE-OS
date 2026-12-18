#!/usr/bin/env python3
"""K6 fail-closed integration gate regressions."""
import json,subprocess,sys
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
def main():
 m=json.loads((ROOT/"K6_MANIFEST.json").read_text())
 assert m["activation_authorized"] is False and m["default_boot_path_changed"] is False and m["kernel_directory_changed"] is False
 for key in ("K3","K4","K-SERVICE","K5"): assert m["predecessor_acceptance"][key]["accepted"] is False
 subprocess.run([sys.executable,str(ROOT/"scripts/audit_k6.py")],check=True)
 binary=ROOT/"build_k6_gate_tests"
 subprocess.run(["rustc","--edition=2024","--test",str(ROOT/"src/k6/mod.rs"),"-o",str(binary)],check=True)
 subprocess.run([str(binary)],check=True); binary.unlink(missing_ok=True)
 print("K6 integration gate tests: PASS")
if __name__=="__main__": main()

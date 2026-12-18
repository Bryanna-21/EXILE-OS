#!/usr/bin/env python3
"""Verify J5 stays opt-in and build the unchanged default plus explicit --j5 image."""
import os, pathlib, subprocess, sys, tempfile
ROOT=pathlib.Path(__file__).resolve().parents[1]
KERNEL=(ROOT/"src/kernel.rs").read_text(encoding="utf-8")
J4=(ROOT/"src/j4/mod.rs").read_text(encoding="utf-8")
BUILD=(ROOT/"scripts/build.py").read_text(encoding="utf-8")
J5=ROOT/"src/j5"
if "#[cfg(euk_j5)]" not in J4 or 'pub mod j5;' not in J4: raise SystemExit("J5 nested cfg module missing")
if "j5::" in KERNEL: raise SystemExit("J5 must not be invoked from the boot path")
if "--j5" not in BUILD or "if a.j5: a.j4 = True" not in BUILD or "euk_j5" not in BUILD: raise SystemExit("J5 build dependency/cfg missing")
if "if a.j4: a.j3 = True" not in BUILD: raise SystemExit("J4 predecessor dependency missing")
production="\n".join(p.read_text(encoding="utf-8") for p in J5.glob("*.rs") if p.name!="tests.rs")
bridge=(ROOT/"src/j4/firmware_bridge.rs").read_text(encoding="utf-8")
for token in ("J4FirmwarePlan","j4_local_apic_candidate","j4_ioapic_candidate","j4_isa_source_candidate","HardwareEvidenceRequired","validate_freshness"):
    if token not in bridge: raise SystemExit("Missing J5-to-J4 bridge contract: "+token)
for token in ("pub fn from_madt","pub fn gsi_candidate","pub fn j4_local_apic_candidate","pub fn j4_ioapic_candidate","pub fn j4_isa_source_candidate","HardwareEvidenceRequired"):
    if token not in production: raise SystemExit("Missing J5 architecture contract: "+token)
for forbidden in ("asm!","global_asm","read_volatile","write_volatile","core::arch","irq::dispatch","ProgramMsi","EnableInterrupts"):
    if forbidden in production: raise SystemExit("Forbidden hardware operation marker: "+forbidden)
if "gsi_limit_exclusive: None" not in production: raise SystemExit("IOAPIC capacity must remain unknown")
if "verified_capabilities: None" not in production: raise SystemExit("Firmware cannot assert J4 capabilities")
env=dict(os.environ)
with tempfile.TemporaryDirectory(prefix="euk-j5-build-") as tmp:
    def run(label,*flags):
        out=pathlib.Path(tmp)/label
        cmd=[sys.executable,str(ROOT/"scripts/build.py"),"--output",str(out),*flags]
        r=subprocess.run(cmd,cwd=ROOT,capture_output=True,text=True,env=env,timeout=900)
        if r.returncode: print(r.stdout);print(r.stderr);raise SystemExit(label+" kernel build failed")
        return r.stdout
    default=run("default")
    if "--cfg euk_j5" in default or "--cfg euk_j4" in default: raise SystemExit("Default build unexpectedly enables J4/J5")
    opt=run("j5","--j5")
    for cfg in ("euk_j5","euk_j4","euk_j3","euk_j2","euk_j1","euk_i1","euk_g3"):
        if "--cfg "+cfg not in opt: raise SystemExit("--j5 missing dependency cfg "+cfg)
print("J5 default isolation and explicit --j5 dependency-chain builds PASS.")

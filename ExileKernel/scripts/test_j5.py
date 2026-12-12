#!/usr/bin/env python3
"""Run actual J5 catalogue tests and compile the same source as no_std."""
from pathlib import Path
import subprocess, tempfile, sys
ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(Path(__file__).resolve().parent))
import j5_common
REQUIRED=[
"normalizes_actual_parsed_madt_table","j4_ioapic_adapter_rejects_forged_firmware_fact",
"j4_source_adapter_rejects_forged_firmware_fact","rejects_zero_generation","rejects_out_of_bounds_firmware_counts","rejects_unaligned_local_apic",
"retains_local_apic_firmware_facts","duplicate_processor_uid_is_rejected",
"duplicate_processor_apic_id_is_rejected","ioapic_duplicate_firmware_id_is_rejected",
"ioapic_duplicate_physical_address_is_rejected","ioapic_invalid_address_is_rejected","ioapic_duplicate_gsi_base_is_rejected",
"ioapic_gsi_capacity_remains_unknown","isa_override_defaults_are_normalized","override_and_normalized_isa_candidate_share_identity",
"rejects_isa_source_outside_isa_range","duplicate_nmi_is_rejected","conflicting_nmi_is_rejected",
"rejects_nmi_for_unknown_processor","nmi_all_processors_sentinel_is_preserved",
"catalogue_capacity_is_bounded","generation_stales_old_references",
"default_isa_candidate_is_available_without_override","invalid_isa_candidate_is_not_constructed",
"hardware_evidence_is_always_required"
]
with tempfile.TemporaryDirectory(prefix="euk-j5-") as tmp:
    out=Path(tmp)
    exe=j5_common.compile_rust(out,True)
    src=(ROOT/"src/j5/mod.rs").read_text(encoding="utf-8")
    missing=[name for name in REQUIRED if f"fn {name}" not in src]
    if missing: raise SystemExit("Missing J5 tests: "+", ".join(missing))
    listing=subprocess.run([str(exe),"--list","--format=terse"],check=True,capture_output=True,text=True).stdout.splitlines()
    count=sum(line.endswith(": test") for line in listing)
    if count<len(REQUIRED): raise SystemExit(f"Expected {len(REQUIRED)} J5 tests, found {count}")
    run=subprocess.run([str(exe),"--test-threads=1"],capture_output=True,text=True)
    print(run.stdout,end="")
    if run.returncode: print(run.stderr,end=""); raise SystemExit("J5 Rust host tests FAILED")
    j5_common.compile_rust(out/"nostd",False)
print(f"J5 host tests and warnings-denied no_std compile PASS ({count} tests).")

#!/usr/bin/env python3
"""Static G5 package audit; does not claim compiler or hardware validation."""
from pathlib import Path
import ast

root = Path(__file__).resolve().parents[1]
g5 = root / "src/g5"
expected = {
    "mod.rs", "abi.rs", "access_control.rs", "arguments.rs", "audit.rs",
    "capability_owner.rs", "capability_transfer.rs", "copy_user.rs", "dispatch.rs",
    "entry.rs", "errors.rs", "handle_access.rs", "handlers.rs", "integration.rs",
    "ipc_policy.rs", "numbers.rs", "policy.rs", "process_identity.rs",
    "process_policy_table.rs", "owner_context.rs", "return_path.rs",
    "return_validation.rs", "security_context.rs", "selftest.rs", "service.rs",
    "syscall_frame.rs", "syscall_registry.rs", "user_range.rs", "user_string.rs",
    "d5_owner.rs", "d6_ipc.rs",
}
actual = {p.name for p in g5.glob("*.rs")}
missing = expected - actual
extra = actual - expected
if missing or extra:
    raise SystemExit(f"G5 source inventory mismatch; missing={sorted(missing)}, extra={sorted(extra)}")
for name in expected:
    content = (g5 / name).read_text(encoding="utf-8")
    if len(content.strip()) < 120:
        raise SystemExit(f"G5 source file is unexpectedly small: {name}")
    if any(token in content for token in ("todo!()", "unimplemented!()")):
        raise SystemExit(f"placeholder macro found in {name}")
    if "unsafe" in content:
        raise SystemExit(f"unsafe code requires separate review and is not permitted in G5 overlay: {name}")
mod = (g5 / "mod.rs").read_text(encoding="utf-8")
for name in expected - {"mod.rs", "selftest.rs"}:
    module = name[:-3]
    if f"pub mod {module};" not in mod:
        raise SystemExit(f"module not exported: {module}")
if "pub mod elf;" in mod or "pub mod address_space;" in mod or "pub mod process_table;" in mod:
    raise SystemExit("G5 duplicates an existing D5/G4 subsystem")
if "usermode::{SyscallError,UserMemory}" not in (g5 / "copy_user.rs").read_text():
    raise SystemExit("G5 user-copy adapter no longer delegates to D5 UserMemory")
if "crate::usermode::validate_return_frame" not in (g5 / "return_validation.rs").read_text():
    raise SystemExit("G5 return validation no longer delegates to D5")
if "crate::g5::numbers::is_d5(number)" not in (g5 / "syscall_registry.rs").read_text():
    raise SystemExit("G5 registry may duplicate D5 syscall numbers")
for script in (root / "scripts/test_g5.py", root / "scripts/audit_g5.py"):
    ast.parse(script.read_text(encoding="utf-8"), filename=str(script))
print(f"G5 static audit passed: {len(expected)-1} implementation modules + mod.rs; no duplicate D5/G4 loader, address-space, or process-table module.")
print("Compiler, no_std target, syscall hardware path, and QEMU behavior are not established by this static audit.")

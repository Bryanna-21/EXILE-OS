#!/usr/bin/env python3
"""Unit tests for the H4 overlay path allowlist."""
import importlib.util
from pathlib import Path

script = Path(__file__).with_name("apply_h4.py")
spec = importlib.util.spec_from_file_location("apply_h4", script)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

def rejects(path: str) -> bool:
    try:
        module.safe_member_path(path)
        return False
    except ValueError:
        return True

assert not rejects("ExileKernel/src/h4/mod.rs")
assert not rejects(".github/workflows/euk-h4.yml")
assert rejects("../Kernel/boot.S")
assert rejects("Kernel/boot.S")
assert rejects(".git/config")
assert rejects("Cargo.toml")
assert rejects("ExileKernel/src/kernel.rs/../../Kernel/boot.S")
assert rejects("unrelated/readme.md")
print("H4 APPLY ALLOWLIST TESTS PASSED")

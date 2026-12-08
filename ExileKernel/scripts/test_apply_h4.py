#!/usr/bin/env python3
"""Unit tests for the H4 overlay path allowlist."""
import importlib.util
import hashlib
from io import BytesIO
from pathlib import Path
import zipfile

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
payload = b"verified H4 payload"
digest = hashlib.sha256(payload).hexdigest()
archive = BytesIO()
with zipfile.ZipFile(archive, "w") as bundle:
    bundle.writestr("ExileKernel/src/h4/mod.rs", payload)
    bundle.writestr("H4_SHA256SUMS.txt", f"{digest}  ExileKernel/src/h4/mod.rs" + chr(10))
    bundle.writestr("H4_DELIVERY.txt", "branch=target")
archive.seek(0)
with zipfile.ZipFile(archive) as bundle:
    members = module.verify_archive(bundle)
assert members == [(module.safe_member_path("ExileKernel/src/h4/mod.rs"), payload)]

bad = BytesIO()
with zipfile.ZipFile(bad, "w") as bundle:
    bundle.writestr("ExileKernel/src/h4/mod.rs", payload)
    bundle.writestr("H4_SHA256SUMS.txt", f"{'0' * 64}  ExileKernel/src/h4/mod.rs" + chr(10))
bad.seek(0)
try:
    with zipfile.ZipFile(bad) as bundle:
        module.verify_archive(bundle)
except ValueError:
    pass
else:
    raise AssertionError("tampered overlay must fail checksum verification")
print("H4 APPLY ALLOWLIST + CHECKSUM TESTS PASSED")

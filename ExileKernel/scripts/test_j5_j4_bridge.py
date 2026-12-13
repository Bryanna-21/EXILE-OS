#!/usr/bin/env python3
"""Compile and test the actual J4+J5 modules and candidate bridge, then no_std-check them."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
ACPI = ROOT / "src" / "acpi" / "mod.rs"
J4 = ROOT / "src" / "j4" / "mod.rs"


def rust_path(path: Path) -> str:
    resolved = path.resolve()
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run(
            [cygpath, "-m", str(resolved)],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
    return resolved.as_posix()


def main():
    rustc = os.environ.get("EUK_RUSTC") or shutil.which("rustc")
    if not rustc:
        raise SystemExit("rustc not found; activate the pinned Rust 1.91.1 toolchain")

    declarations = (
        f'#[path = "{rust_path(ACPI)}"] pub mod acpi;\n'
        f'#[path = "{rust_path(J4)}"] pub mod j4;\n'
    )
    with tempfile.TemporaryDirectory(prefix="euk-j5-j4-bridge-") as temporary:
        out = Path(temporary)
        test_root = out / "j4_j5_bridge_tests.rs"
        test_root.write_text(declarations, encoding="utf-8")
        binary = out / ("j4-j5-bridge-tests.exe" if os.name == "nt" else "j4-j5-bridge-tests")
        subprocess.run(
            [rustc, "--edition=2024", "--test", "--cfg", "euk_j5",
             "-A", "dead_code", "-A", "unused_imports", str(test_root), "-o", str(binary)],
            check=True,
        )
        listing = subprocess.run(
            [str(binary), "--list", "--format=terse"],
            check=True, capture_output=True, text=True,
        ).stdout
        for name in (
            "normalized_firmware_becomes_candidate_only_j4_plan",
            "stale_catalogue_reference_fails_closed",
        ):
            if name not in listing:
                raise SystemExit("missing J4/J5 bridge test: " + name)
        subprocess.run(
            [str(binary), "firmware_bridge::tests", "--test-threads=1"],
            check=True,
        )

        nostd_root = out / "j4_j5_bridge_nostd.rs"
        nostd_root.write_text("#![no_std]\n" + declarations, encoding="utf-8")
        subprocess.run(
            [rustc, "--edition=2024", "--crate-type=lib", "--cfg", "euk_j5",
             "--cfg", "j4_standalone", "-D", "warnings", "-A", "dead_code",
             "-A", "unused_imports", str(nostd_root), "-o", str(out / "j4-j5-bridge.rmeta")],
            check=True,
        )
    print("J5/J4 bridge host tests and warnings-denied no_std compile PASS.")


if __name__ == "__main__":
    main()

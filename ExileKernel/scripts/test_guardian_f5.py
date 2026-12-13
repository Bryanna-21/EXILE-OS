import json
import os
import pathlib
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
ROOT_MODULES = ("bootinfo", "memory", "range", "memmap_norm", "boot_foundation")
GUARDIAN_MODULES = ("guardian", "guardian_a2", "guardian_b", "guardian_c", "guardian_d", "guardian_e", "guardian_f", "guardian_f5")

def harness(test_mode):
    prefix = "#![allow(dead_code, unused_imports)]\n"
    prefix += "extern crate std;\n" if test_mode else "#![no_std]\n"
    declarations = "".join(
        f"#[path={json.dumps((SRC / f'{name}.rs').resolve().as_posix())}] mod {name};\n"
        for name in ROOT_MODULES
    )
    declarations += "".join(
        f"#[path={json.dumps((SRC / name / 'mod.rs').resolve().as_posix())}] mod {name};\n"
        for name in GUARDIAN_MODULES
    )
    return prefix + declarations

def main():
    rustc = shutil.which(os.environ.get("RUSTC", "rustc"))
    if not rustc:
        raise SystemExit("pinned rustc unavailable")
    for test_mode in (False, True):
        with tempfile.TemporaryDirectory() as directory:
            source = pathlib.Path(directory) / "guardian_f5_harness.rs"
            output = pathlib.Path(directory) / "guardian_f5_tests"
            source.write_text(harness(test_mode))
            command = [rustc, "--edition=2024", "-D", "warnings"]
            command += ["--test"] if test_mode else ["--crate-type", "lib"]
            command += [str(source), "-o", str(output)]
            subprocess.run(command, cwd=ROOT, check=True)
            if test_mode:
                subprocess.run([str(output), "guardian_f5::"], check=True)
    print("GUARDIAN Phase F5 no_std compile and host tests passed")

if __name__ == "__main__":
    main()

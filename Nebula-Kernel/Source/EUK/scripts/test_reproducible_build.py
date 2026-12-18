#!/usr/bin/env python3
"""Build the opt-in K5 release candidate twice and require byte-identical ELF artifacts."""
from pathlib import Path
import hashlib
import os
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "scripts" / "build.py"


def digest(path: Path) -> tuple[str, int]:
    data = path.read_bytes()
    return hashlib.sha256(data).hexdigest(), len(data)


def main() -> None:
    env = os.environ.copy()
    env.update({
        "SOURCE_DATE_EPOCH": "1",
        "LC_ALL": "C",
        "TZ": "UTC",
    })
    with tempfile.TemporaryDirectory(prefix="euk-k5-repro-") as temporary:
        root = Path(temporary)
        outputs = (root / "first", root / "second")
        for index, output in enumerate(outputs, start=1):
            subprocess.run(
                [sys.executable, str(BUILD), "--k5", "--test-exit", "--output", str(output)],
                cwd=ROOT, env=env, check=True,
            )
            elf = output / "euk.elf"
            if not elf.is_file() or elf.stat().st_size == 0:
                raise SystemExit(f"K5 reproducibility build {index} did not produce euk.elf")

        first_hash, first_size = digest(outputs[0] / "euk.elf")
        second_hash, second_size = digest(outputs[1] / "euk.elf")
        if first_size != second_size or first_hash != second_hash:
            raise SystemExit(
                "K5 reproducible-build check FAILED: "
                f"first={first_size} bytes sha256={first_hash}; "
                f"second={second_size} bytes sha256={second_hash}"
            )
        print(
            "K5 reproducible-build check PASS: "
            f"{first_size} bytes; sha256={first_hash}",
            flush=True,
        )


if __name__ == "__main__":
    main()

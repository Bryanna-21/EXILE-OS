#!/usr/bin/env python3
"""Exercise H3 integration against isolated copies of all touched repository files."""
from pathlib import Path
import subprocess
import sys
import tempfile

SCRIPT = Path(__file__).with_name("apply_h3.py")

with tempfile.TemporaryDirectory(prefix="euk-h3-patcher-") as td:
    repo = Path(td)
    exile = repo / "ExileKernel"
    (exile / "src").mkdir(parents=True)
    (exile / "scripts").mkdir()
    (repo / ".github" / "workflows").mkdir(parents=True)

    (exile / "src" / "kernel.rs").write_text(
        "#![no_std]\n#[allow(dead_code)]\nmod h2;\n#[cfg(euk_high_half)]\nmod u2;\n",
        encoding="utf-8",
    )
    (exile / "scripts" / "test_f4.py").write_text(
        'modules = (\n'
        '    ("frame_alloc", ROOT / "src" / "frame_alloc.rs"),\n'
        '    ("virt_addr", ROOT / "src" / "virt_addr.rs"),\n'
        ')\n',
        encoding="utf-8",
    )
    (exile / "scripts" / "test.py").write_text(
        'mission_f_modules = (\n'
        '    ("frame_alloc", root / "src" / "frame_alloc.rs"),\n'
        '    ("virt_addr", root / "src" / "virt_addr.rs"),\n'
        ')\n',
        encoding="utf-8",
    )
    (repo / ".github" / "workflows" / "euk-u2.yml").write_text(
        "name: EUK F4 and U2 Candidate Validation\n"
        "on:\n  push:\n    branches:\n"
        "      - delivery/euk-f4-clean-2026-12-06\n    paths:\n"
        "      - \"Nebula-Kernel/Source/EUK/**\"\n"
        "      - \".github/workflows/euk-u2.yml\"\n"
        "      - name: Run U2 host tests\n",
        encoding="utf-8",
    )

    subprocess.run([sys.executable, str(SCRIPT), "--root", str(exile), "--skip-base-check"], check=True)

    kernel = (exile / "src" / "kernel.rs").read_text(encoding="utf-8")
    assert kernel.count("mod h3;") == 1
    assert kernel.index("mod h2;") < kernel.index("mod h3;") < kernel.index("mod u2;")
    assert "h3::" not in kernel

    for path in (exile / "scripts" / "test_f4.py", exile / "scripts" / "test.py"):
        text = path.read_text(encoding="utf-8")
        assert text.count('("h2",') == 1

    workflow = (repo / ".github" / "workflows" / "euk-u2.yml").read_text(encoding="utf-8")
    assert workflow.count("delivery/euk-h3-memory-reclamation-2026-12-07") == 1
    assert workflow.count("python3 Nebula-Kernel/Source/EUK/scripts/test_h3.py") == 1
    first = {
        path: path.read_bytes()
        for path in (
            exile / "src" / "kernel.rs",
            exile / "scripts" / "test_f4.py",
            exile / "scripts" / "test.py",
            repo / ".github" / "workflows" / "euk-u2.yml",
        )
    }
    subprocess.run([sys.executable, str(SCRIPT), "--root", str(exile), "--skip-base-check"], check=True)
    for path, content in first.items():
        assert path.read_bytes() == content

print("H3 integration patcher tests passed (all files, idempotence, dormant boot).")

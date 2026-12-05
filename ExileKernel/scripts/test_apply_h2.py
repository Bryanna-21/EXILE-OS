from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

SOURCE = Path(__file__).with_name("apply_h2.py")

KERNEL = (
    "#[allow(dead_code)]\nmod frame_alloc;\n"
    '    if frames.check_invariants().is_err() {\n'
    '        fail("physical frame allocator audit");\n'
    "    }\n"
)
VM = "pub mod frame_source;\n"

def setup(root, kernel=KERNEL, vm=VM):
    (root / "scripts").mkdir(parents=True)
    (root / "src" / "e3" / "vm").mkdir(parents=True)
    shutil.copy2(SOURCE, root / "scripts" / "apply_h2.py")
    (root / "src" / "kernel.rs").write_text(kernel, encoding="utf-8")
    (root / "src" / "e3" / "vm" / "mod.rs").write_text(vm, encoding="utf-8")
    return root / "scripts" / "apply_h2.py"

def run(script, expected=0):
    result = subprocess.run(
        [sys.executable, str(script)],
        capture_output=True,
        text=True
    )
    assert result.returncode == expected, result.stdout + result.stderr
    return result

with tempfile.TemporaryDirectory(prefix="h2-patch-tests-") as td:
    base = Path(td)

    # Apply both edits, then prove idempotence.
    root = base / "success"
    script = setup(root)
    run(script)
    kernel = (root / "src" / "kernel.rs").read_text(encoding="utf-8")
    vm = (root / "src" / "e3" / "vm" / "mod.rs").read_text(encoding="utf-8")
    assert kernel.count("mod h2;") == 1
    assert kernel.count("H2 ownership self-check") == 1
    assert vm.count("pub mod h2_provider;") == 1
    run(script)
    assert kernel == (root / "src" / "kernel.rs").read_text(encoding="utf-8")
    assert vm == (root / "src" / "e3" / "vm" / "mod.rs").read_text(encoding="utf-8")

    # Missing VM anchor: neither file may change.
    root = base / "missing-vm"
    script = setup(root, vm="pub mod geometry;\n")
    before_k = (root / "src" / "kernel.rs").read_bytes()
    before_v = (root / "src" / "e3" / "vm" / "mod.rs").read_bytes()
    run(script, expected=1)
    assert before_k == (root / "src" / "kernel.rs").read_bytes()
    assert before_v == (root / "src" / "e3" / "vm" / "mod.rs").read_bytes()

    # Ambiguous kernel anchor: neither file may change.
    root = base / "ambiguous-kernel"
    script = setup(root, kernel=KERNEL + "#[allow(dead_code)]\nmod frame_alloc;\n")
    before_k = (root / "src" / "kernel.rs").read_bytes()
    before_v = (root / "src" / "e3" / "vm" / "mod.rs").read_bytes()
    run(script, expected=1)
    assert before_k == (root / "src" / "kernel.rs").read_bytes()
    assert before_v == (root / "src" / "e3" / "vm" / "mod.rs").read_bytes()

print("H2 transactional patcher tests passed.")
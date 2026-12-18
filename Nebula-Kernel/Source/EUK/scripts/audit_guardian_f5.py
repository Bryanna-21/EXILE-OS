from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
F5 = SRC / "guardian_f5"
EXPECTED = {"error.rs", "gate.rs", "mod.rs", "tests.rs"}

def main():
    actual = {p.name for p in F5.glob("*.rs")}
    assert actual == EXPECTED, (sorted(EXPECTED - actual), sorted(actual - EXPECTED))
    kernel = (SRC / "kernel.rs").read_text()
    assert '#[cfg(euk_guardian_f5)]' in kernel
    for module in ("guardian", "guardian_a2", "guardian_b", "guardian_c", "guardian_d", "guardian_e", "guardian_f", "guardian_f5"):
        assert f"mod {module};" in kernel, module
    assert "guardian_f5::" not in kernel, "F5 must not be called by the default boot path"
    for path in F5.glob("*.rs"):
        source = path.read_text()
        assert "unsafe" not in source, f"unsafe code in {path.name}"
    gate = (F5 / "gate.rs").read_text()
    for point in ("KernelOperation", "DeviceAccess", "ProcessOperation", "ServiceOperation",
                  "IpcTransfer", "NetworkIngress", "NetworkEgress"):
        assert point in gate, point
    assert "self.monitor.record(event).is_err() || self.log.append(event).is_err()" in gate
    print("GUARDIAN Phase F5 scope and fail-closed integration audit passed")

if __name__ == "__main__":
    main()

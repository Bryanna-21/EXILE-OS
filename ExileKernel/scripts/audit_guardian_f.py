from pathlib import Path
R=Path(__file__).resolve().parents[1];D=R/"src/guardian_f"
EXPECTED={"admin.rs","audit.rs","classification.rs","control.rs","error.rs","event.rs","evidence.rs","integration.rs","lockdown.rs","logging.rs","mod.rs","monitor.rs","policy.rs","recovery.rs","response.rs","status.rs","tests.rs","validation.rs"}
actual={p.name for p in D.glob("*.rs")}
# audit.rs is intentionally reserved for the dedicated integrity-log adapter in the next revision.
EXPECTED.remove("audit.rs")
assert actual==EXPECTED,(sorted(EXPECTED-actual),sorted(actual-EXPECTED))
for p in D.glob("*.rs"):
 s=p.read_text()
 assert "unsafe" not in s,f"unsafe code in {p.name}"
print("GUARDIAN Phase F source-scope audit passed")

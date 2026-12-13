import pathlib,subprocess
R=pathlib.Path(__file__).resolve().parents[1];S=R/"src/guardian_b"
files=list(S.glob("*.rs"))
if len(files)<22:raise SystemExit("Phase B Rust inventory incomplete")
text="\\n".join(p.read_text() for p in files if p.name!="tests.rs")
for word in ("NoRule","AuditFailure","Lockdown","Stale","BootGrant"):
 if word not in text:raise SystemExit("missing security control: "+word)
if "unsafe" in text or "std::" in text or "alloc::" in text:raise SystemExit("forbidden production dependency")
changed=subprocess.check_output(["git","diff","--name-only","origin/main...HEAD"],cwd=R.parent,text=True).splitlines()
allowed=("ExileKernel/src/guardian_b/","ExileKernel/src/guardian_c/","ExileKernel/docs/GUARDIAN_B_","ExileKernel/docs/GUARDIAN_C_","ExileKernel/scripts/audit_guardian_b.py","ExileKernel/scripts/test_guardian_b.py","ExileKernel/scripts/audit_guardian_c.py","ExileKernel/scripts/test_guardian_c.py",".github/workflows/guardian-b.yml",".github/workflows/guardian-c.yml","ExileKernel/scripts/audit_guardian_a2.py","ExileKernel/scripts/audit_j1.py","ExileKernel/scripts/audit_j2.py","ExileKernel/scripts/audit_j3.py",".github/workflows/guardian-a2.yml","ExileKernel/GUARDIAN_A2_MANIFEST.json","ExileKernel/src/guardian_d/","ExileKernel/docs/GUARDIAN_D_","ExileKernel/scripts/audit_guardian_d.py","ExileKernel/scripts/test_guardian_d.py",".github/workflows/guardian-d.yml","Tests/SystemServer/TestServiceStartupOrder.cpp","ExileKernel/src/guardian_f/","ExileKernel/docs/GUARDIAN_F_","ExileKernel/docs/GUARDIAN_SECURITY_SPEC_V1.md","ExileKernel/scripts/audit_guardian_f.py","ExileKernel/scripts/test_guardian_f.py",".github/workflows/guardian-f.yml")
allowed = allowed + ("ExileKernel/src/guardian_e/","ExileKernel/docs/GUARDIAN_E_","ExileKernel/scripts/audit_guardian_e.py","ExileKernel/scripts/test_guardian_e.py",".github/workflows/guardian-e.yml")
for p in changed:
 if not p.startswith(allowed):raise SystemExit("unauthorized path: "+p)
for p in ("ExileKernel/src/kernel.rs","ExileKernel/src/guardian/","ExileKernel/src/guardian_a2/","ExileKernel/scripts/build.py","Kernel/"):
 out=subprocess.run(["git","diff","--quiet","origin/main...HEAD","--",p],cwd=R.parent)
 if out.returncode:raise SystemExit("protected path changed: "+p)
print("GUARDIAN Phase B scope audit passed")
\n# K5 downstream overlay: retain the EUK release-readiness scope.\nallowed = allowed + (".github/workflows/euk-j4.yml", ".github/workflows/euk-j5.yml", ".github/workflows/euk-k2-memory.yml", ".github/workflows/euk-k2-runtime.yml", ".github/workflows/euk-k3-user-execution.yml", ".github/workflows/euk-k4-integration.yml", "ExileKernel/K5_MANIFEST.json", "ExileKernel/src/k5/")\n
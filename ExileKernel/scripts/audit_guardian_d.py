import pathlib,re,subprocess
R=pathlib.Path(__file__).resolve().parents[1];S=R/"src/guardian_d";files=list(S.glob("*.rs"))
if len(files)<20: raise SystemExit("Phase D Rust inventory incomplete")
src="\n".join(p.read_text(encoding="utf-8") for p in files if p.name!="tests.rs")
for token in ("ProcessIdentity","CapabilitySet","ProcessRegistry","ResourceLimits","ExecutionProfile","ServiceRegistry","IpcEndpoint","authorize_send","ShareGrant","authorize_process"):
 if token not in src: raise SystemExit("missing Phase D security control: "+token)
if re.search(r"\bunsafe\b|\bstd::|\balloc::|\bVec\s*<|\bBox\s*<",src): raise SystemExit("forbidden production dependency")
changed=subprocess.check_output(["git","diff","--name-only","origin/main...HEAD"],cwd=R.parent,text=True).splitlines()
allowed=("ExileKernel/src/guardian_d/","ExileKernel/docs/GUARDIAN_D_","ExileKernel/scripts/audit_guardian_d.py","ExileKernel/scripts/test_guardian_d.py",".github/workflows/guardian-d.yml","ExileKernel/scripts/audit_guardian_b.py","ExileKernel/scripts/audit_guardian_c.py","ExileKernel/scripts/audit_j1.py","ExileKernel/scripts/audit_j2.py","ExileKernel/scripts/audit_j3.py","Tests/SystemServer/TestServiceStartupOrder.cpp","ExileKernel/src/guardian_f/","ExileKernel/docs/GUARDIAN_F_","ExileKernel/docs/GUARDIAN_SECURITY_SPEC_V1.md","ExileKernel/scripts/audit_guardian_f.py","ExileKernel/scripts/test_guardian_f.py",".github/workflows/guardian-f.yml")
allowed = allowed + ("ExileKernel/src/guardian_e/","ExileKernel/docs/GUARDIAN_E_","ExileKernel/scripts/audit_guardian_e.py","ExileKernel/scripts/test_guardian_e.py",".github/workflows/guardian-e.yml")
for p in changed:
 if not p.startswith(allowed): raise SystemExit("unauthorized Phase D path: "+p)
for p in ("ExileKernel/src/kernel.rs","ExileKernel/src/guardian/","ExileKernel/src/guardian_a2/","ExileKernel/scripts/build.py","Kernel/"):
 if subprocess.run(["git","diff","--quiet","origin/main...HEAD","--",p],cwd=R.parent).returncode: raise SystemExit("protected path changed: "+p)
print("GUARDIAN Phase D scope audit passed")
\n# K5 downstream overlay: retain the EUK release-readiness scope.\nallowed = allowed + (".github/workflows/euk-j4.yml", ".github/workflows/euk-j5.yml", ".github/workflows/euk-k2-memory.yml", ".github/workflows/euk-k2-runtime.yml", ".github/workflows/euk-k3-user-execution.yml", ".github/workflows/euk-k4-integration.yml", "ExileKernel/K5_MANIFEST.json", "ExileKernel/src/k5/")\n
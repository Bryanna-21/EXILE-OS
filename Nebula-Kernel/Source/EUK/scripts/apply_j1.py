from pathlib import Path
import argparse
p = argparse.ArgumentParser()
p.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
args = p.parse_args()
root = args.root.resolve()
kernel = root / "src/kernel.rs"
build = root / "scripts/build.py"
for required in (root / "src/i1/mod.rs", root / "scripts/apply_i1.py", root / "scripts/audit_i1.py"):
    if not required.is_file(): raise SystemExit(f"I1 integration required before J1: {required}")
k = kernel.read_text(encoding="utf-8")
anchor = "#[cfg(euk_i1)]\n#[allow(dead_code)]\nmod i1;\n"
block = "// J1 device-bound interrupt resource management; dormant unless --j1 is explicit.\n#[cfg(euk_j1)]\n#[allow(dead_code)]\nmod j1;\n"
if block not in k:
    if k.count(anchor) != 1: raise SystemExit("Expected one I1 module anchor; no files written.")
    k = k.replace(anchor, anchor + block, 1)
b = build.read_text(encoding="utf-8")
if "p.add_argument('--j1'," not in b:
    anchor = "p.add_argument('--i1',"
    if b.count(anchor) != 1: raise SystemExit("Expected one --i1 build argument; no files written.")
    end = b.find("\n", b.index(anchor))
    b = b[:end+1] + "p.add_argument('--j1', action='store_true', help='J1: device-bound interrupt-vector allocation; implies --i1; no hardware programming')\n" + b[end+1:]
if "if a.j1: a.i1 = True" not in b:
    anchor = "if a.i1: a.g3 = True"
    if b.count(anchor) != 1: raise SystemExit("Expected I1 dependency line; no files written.")
    b = b.replace(anchor, "if a.j1: a.i1 = True  # J1 requires I1 device identity and G3 vector planning\n" + anchor, 1)
cfg = "(['--cfg','euk_i1'] if a.i1 else [])"
if "(['--cfg','euk_j1'] if a.j1 else [])" not in b:
    if b.count(cfg) != 1: raise SystemExit("Expected one euk_i1 cfg expression; no files written.")
    b = b.replace(cfg, cfg + " + (['--cfg','euk_j1'] if a.j1 else [])", 1)
kernel.write_text(k, encoding="utf-8", newline="\n")
build.write_text(b, encoding="utf-8", newline="\n")
print("J1 integration applied; default build remains opt-out.")

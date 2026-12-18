import json,os,pathlib,shutil,subprocess,tempfile
R=pathlib.Path(__file__).resolve().parents[1];K=R/"src"
M=(("bootinfo","bootinfo.rs"),("memory","memory.rs"),("range","range.rs"),("memmap_norm","memmap_norm.rs"),("boot_foundation","boot_foundation.rs"),("guardian","guardian/mod.rs"),("guardian_a2","guardian_a2/mod.rs"),("guardian_b","guardian_b/mod.rs"),("guardian_c","guardian_c/mod.rs"),("guardian_d","guardian_d/mod.rs"))
def main():
 c=shutil.which(os.environ.get("RUSTC","rustc"))
 if not c: raise SystemExit("pinned rustc unavailable")
 for test in (False,True):
  source="#![allow(dead_code,unused_imports)]\n"+("extern crate std;\n" if test else "#![no_std]\n")+"".join(f"#[path={json.dumps((K/p).resolve().as_posix())}] mod {n};\n" for n,p in M)
  with tempfile.TemporaryDirectory() as d:
   src=pathlib.Path(d)/"h.rs";src.write_text(source);out=pathlib.Path(d)/"bin"
   args=[c,"--edition=2024","-D","warnings"]+(["--test"] if test else ["--crate-type","lib"])+[str(src),"-o",str(out)]
   subprocess.run(args,cwd=R,check=True)
   if test: subprocess.run([str(out),"guardian_d::"],check=True)
 print("Phase D no_std and host tests passed")
if __name__=="__main__": main()

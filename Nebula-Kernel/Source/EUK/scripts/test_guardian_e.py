import json, pathlib, shutil, subprocess, tempfile, os
ROOT=pathlib.Path(__file__).resolve().parents[1]; SRC=ROOT/"src"
def main():
 rustc=shutil.which(os.environ.get("RUSTC","rustc"))
 if not rustc: raise SystemExit("pinned rustc unavailable")
 for test in (False,True):
  source=("#![allow(dead_code,unused_imports)]\n"+("extern crate std;\n" if test else "#![no_std]\n")+f"#[path={json.dumps((SRC/'guardian_e/mod.rs').resolve().as_posix())}] mod guardian_e;\n")
  with tempfile.TemporaryDirectory() as d:
   p=pathlib.Path(d)/"h.rs";p.write_text(source);out=pathlib.Path(d)/"testbin"
   cmd=[rustc,"--edition=2024","-D","warnings"]+(["--test"] if test else ["--crate-type","lib"])+[str(p),"-o",str(out)]
   subprocess.run(cmd,cwd=ROOT,check=True)
   if test: subprocess.run([str(out),"guardian_e::"],check=True)
 print("GUARDIAN Phase E no_std compile and host tests passed")
if __name__=="__main__": main()

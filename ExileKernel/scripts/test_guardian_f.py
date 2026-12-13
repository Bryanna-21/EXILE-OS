import json,pathlib,shutil,subprocess,tempfile,os
ROOT=pathlib.Path(__file__).resolve().parents[1];SRC=ROOT/"src"
def main():
 c=shutil.which(os.environ.get("RUSTC","rustc"))
 if not c: raise SystemExit("pinned rustc unavailable")
 for test in (False,True):
  source="#![allow(dead_code,unused_imports)]\n"+("extern crate std;\n" if test else "#![no_std]\n")+f"#[path={json.dumps((SRC/'guardian_f/mod.rs').resolve().as_posix())}] mod guardian_f;\n"
  with tempfile.TemporaryDirectory() as d:
   p=pathlib.Path(d)/"h.rs";p.write_text(source);o=pathlib.Path(d)/"out"
   cmd=[c,"--edition=2024","-D","warnings"]+(["--test"] if test else ["--crate-type","lib"])+[str(p),"-o",str(o)]
   subprocess.run(cmd,cwd=ROOT,check=True)
   if test: subprocess.run([str(o),"guardian_f::"],check=True)
 print("GUARDIAN Phase F no_std and host tests passed")
if __name__=="__main__":main()

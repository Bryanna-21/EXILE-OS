#!/usr/bin/env python3
"""G4 host tests and no_std metadata compile using real D5 dependencies."""
import os,pathlib,subprocess
root=pathlib.Path(__file__).resolve().parents[1];out=pathlib.Path(os.environ.get("EUK_TEST_BUILD",root/"build/g4"));out.mkdir(parents=True,exist_ok=True)
rustc=os.environ.get("EUK_HOST_RUSTC","rustc");host_target=os.environ.get("EUK_HOST_TARGET","");target_args=["--target",host_target] if host_target else []
mods={"frame":"src/frame.rs","cpu":"src/cpu.rs","gdt":"src/gdt.rs","irq":"src/irq.rs","timer":"src/timer.rs","thread":"src/thread.rs","runqueue":"src/runqueue.rs","sched":"src/sched.rs","spin":"src/spin.rs","kstack":"src/kstack.rs","context":"src/arch/x86_64/context.rs","switch":"src/arch/x86_64/switch.rs","kthread":"src/kthread.rs","dispatch":"src/dispatch.rs","address_space":"src/d5/address_space.rs","elf":"src/d5/elf.rs","preempt":"src/d5/preempt.rs","process":"src/d5/process.rs","sync":"src/d5/sync.rs","tls":"src/d5/tls.rs","usermode":"src/d5/usermode.rs"}
def rust_path(path):
    resolved = path.resolve()
    if os.name == "nt":
        return resolved.as_posix()
    return subprocess.check_output(
        ["cygpath", "-m", str(resolved)], text=True
    ).strip()

decls="".join(f'#[path = "{rust_path(root/p)}"]\npub mod {n};\n' for n,p in mods.items())+f'#[path = "{rust_path(root/"src/g4/mod.rs")}"]\npub mod g4;\n'
hr=out/"g4_host_root.rs";hr.write_text(decls,encoding="utf-8");hb=out/("g4-tests.exe" if host_target.endswith(("windows-gnu","windows-msvc")) or os.name=="nt" else "g4-tests")
subprocess.run([rustc,*target_args,"--edition=2024","--test",str(hr),"-o",str(hb)],check=True);subprocess.run([str(hb),"--test-threads=1"],check=True,env={**os.environ,"RUST_MIN_STACK":"16777216"})
nr=out/"g4_nostd_root.rs";nr.write_text("#![no_std]\n#![allow(dead_code,unused_imports)]\n"+decls,encoding="utf-8")
subprocess.run([rustc,*target_args,"--edition=2024","--crate-type=lib","--emit=metadata",str(nr),"-o",str(out/"g4_nostd.rmeta")],check=True)
print("G4 host tests and no_std metadata compilation passed.")

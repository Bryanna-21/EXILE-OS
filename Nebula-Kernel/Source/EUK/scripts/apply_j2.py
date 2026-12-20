#!/usr/bin/env python3
from pathlib import Path
import argparse, shutil, subprocess, sys
BASE="a34926b4ea4c7e4177184e71d9879b40a363df82"
HERE=Path(__file__).resolve().parents[2]
SRC=Path(__file__).resolve().parents[1]/"src/j2"
p=argparse.ArgumentParser();p.add_argument("--repo-root",type=Path,default=HERE);p.add_argument("--staging",type=Path,default=Path(__file__).resolve().parents[2]);a=p.parse_args();repo=a.repo_root.resolve();stage=a.staging.resolve()
def git(*args):return subprocess.check_output(["git","-C",str(repo),*args],text=True).strip()
head=git("rev-parse","HEAD")
if head!=BASE: raise SystemExit(f"Expected verified main base {BASE}, found {head}; create the delivery branch from the exact base first")
try: remote_main=git("rev-parse","refs/remotes/origin/main")
except subprocess.CalledProcessError: raise SystemExit("origin/main is unavailable; fetch it and verify the baseline before applying J2")
if remote_main!=BASE: raise SystemExit(f"origin/main moved: expected {BASE}, found {remote_main}")
if git("status","--porcelain"): raise SystemExit("Working tree must be clean before applying J2")
branch=git("branch","--show-current")
if branch!="delivery/euk-j2-interrupt-handler-lifecycle-2026-12-11": raise SystemExit(f"Unexpected branch: {branch}")
# Verify exact inspected blobs and integration anchors before creating any files.
expected={"Nebula-Kernel/Source/EUK/src/kernel.rs":"431027b2113ee5c745e25720f4ef055a3ab9fb36","Nebula-Kernel/Source/EUK/scripts/build.py":"83c2c0edbc3864675302e51e3ee5e6273e23c0f8","Nebula-Kernel/Source/EUK/src/j1/registry.rs":"23e721159ddc5898206bead954f608a8c346c97b","Nebula-Kernel/Source/EUK/src/j1/record.rs":"712c2d4da1ad8001da40d90fb74462fef5bd1899","Nebula-Kernel/Source/EUK/src/j1/error.rs":"92145a310a8f420125df13bb27951189a21cf4f6","Nebula-Kernel/Source/EUK/src/j1/mod.rs":"f0fa529028e9b958bdd20b5fcd5f65c946e418ee","Nebula-Kernel/Source/EUK/src/j1/handle.rs":"ed72f21882bfef6fd417a8ce571dde4ebe5da917","Nebula-Kernel/Source/EUK/src/irq.rs":"404ba18293a15f56553e3cc979abe4fbd5ba651d","Nebula-Kernel/Source/EUK/src/g3/interrupt.rs":"b444884857642ef8c6ac56c00debac4e74187a26","Nebula-Kernel/Source/EUK/src/j1/i1_adapter.rs":"ddbb580e1cd20a4d7d82306dd492a3fcd8372484"}
for rel,sha in expected.items():
    if git("rev-parse",f"{BASE}:{rel}")!=sha: raise SystemExit(f"Inspected baseline blob changed: {rel}")
if (repo/"Nebula-Kernel/Source/EUK/src/j2").exists() or (repo/"Nebula-Kernel/Source/EUK/src/j1/snapshot.rs").exists() or (repo/"Nebula-Kernel/Source/EUK/J2_MANIFEST.json").exists(): raise SystemExit("J2 target paths already exist; refusing overwrite")
if "claim_handler_binding" in (repo/"Nebula-Kernel/Source/EUK/src/j1/registry.rs").read_text(): raise SystemExit("J1 already has a J2 binding extension; refusing duplicate patch")
# Check every textual patch anchor before copying anything.
checks={
 "Nebula-Kernel/Source/EUK/src/j1/registry.rs":["    pub fn begin_release(\n","        if caller != record.holder {\n            return Err(J1Error::WrongHolder);\n        }"],
 "Nebula-Kernel/Source/EUK/src/j1/record.rs":["    pub(super) vectors: VectorSet,"],
 "Nebula-Kernel/Source/EUK/src/j1/error.rs":["    WrongHolder,"],
 "Nebula-Kernel/Source/EUK/src/j1/mod.rs":["pub mod statistics;"],
 "Nebula-Kernel/Source/EUK/src/j1/handle.rs":["    pub const fn id(&self) -> InterruptId {"],
 "Nebula-Kernel/Source/EUK/src/kernel.rs":["#[cfg(euk_j1)]\n#[allow(dead_code)]\nmod j1;"],
 "Nebula-Kernel/Source/EUK/scripts/build.py":["p.add_argument('--j1', action='store_true', help='J1: device-bound interrupt-vector allocation; implies --i1; no hardware programming')","if a.j1: a.i1 = True","(['--cfg','euk_j1'] if a.j1 else [])"],
}
for rel,needles in checks.items():
 text=(repo/rel).read_text()
 for needle in needles:
  if text.count(needle)!=1: raise SystemExit(f"Expected exactly one integration anchor in {rel}: {needle!r}")
# Check all overlay destinations before copying; this avoids a partial overlay on collisions.
for rel in [Path("Nebula-Kernel/Source/EUK/src/j2"),Path("Nebula-Kernel/Source/EUK/docs"),Path("Nebula-Kernel/Source/EUK/scripts"),Path(".github/workflows")]:
 src=stage/rel
 if not src.exists(): continue
 files=list(src.rglob("*.rs")) if rel==Path("Nebula-Kernel/Source/EUK/src/j2") else (list(src.glob("J2_*")) if rel==Path("Nebula-Kernel/Source/EUK/docs") else (list(src.glob("*j2*")) if rel==Path("Nebula-Kernel/Source/EUK/scripts") else [src/"euk-j2.yml"]))
 for f in files:
  if f.is_file() and (repo/rel/f.relative_to(src)).exists(): raise SystemExit(f"Refusing to overwrite existing path: {(repo/rel/f.relative_to(src)).relative_to(repo)}")
# Copy the authored overlay; never touch Kernel/ or unrelated paths.
for rel in [Path("Nebula-Kernel/Source/EUK/src/j2"),Path("Nebula-Kernel/Source/EUK/docs"),Path("Nebula-Kernel/Source/EUK/scripts"),Path(".github/workflows")]:
    src=stage/rel
    if not src.exists(): continue
    if rel==Path("Nebula-Kernel/Source/EUK/docs"):
        files=list(src.glob("J2_*"))
    elif rel==Path("Nebula-Kernel/Source/EUK/scripts"):
        files=list(src.glob("*j2*") )
    elif rel==Path(".github/workflows"):
        files=[src/"euk-j2.yml"]
    else: files=list(src.rglob("*.rs"))
    for f in files:
        if not f.is_file(): continue
        dest=repo/rel/f.relative_to(src)
        if dest.exists(): raise SystemExit(f"Refusing to overwrite existing path: {dest.relative_to(repo)}")
        dest.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(f,dest)
# Refuse to guess at dependency APIs: verify the inspected J1/G3/IRQ anchors first.
irq_source=(repo/"Nebula-Kernel/Source/EUK/src/irq.rs").read_text()
g3_source=(repo/"Nebula-Kernel/Source/EUK/src/g3/interrupt.rs").read_text()
i1_source=(repo/"Nebula-Kernel/Source/EUK/src/j1/i1_adapter.rs").read_text()
if not all(x in irq_source for x in ("pub fn register(","pub fn deregister(","pub fn owner_of(","ACTIVE_CLOSED")):
    raise SystemExit("Existing IRQ table API differs from the inspected J2 baseline")
if "pub struct VectorPool" not in g3_source or "pub struct VectorLease" not in g3_source:
    raise SystemExit("G3 VectorPool contract differs from the inspected baseline")
if "DeviceTable" not in i1_source:
    raise SystemExit("J1 no longer uses the expected I1 DeviceTable authority")
# J1's lease remains the sole resource owner. Add a narrow, checked obligation/snapshot API.
reg=repo/"Nebula-Kernel/Source/EUK/src/j1/registry.rs";txt=reg.read_text()
if "claim_handler_binding" not in txt:
    txt=txt.replace("    pub fn begin_release(\n", "    pub(crate) fn claim_handler_binding<D: super::identity::DeviceAuthority>(\n        &mut self, handle: &InterruptHandle, devices: &D,\n    ) -> Result<super::snapshot::InterruptLeaseSnapshot> {\n        let index = self.locate(handle)?;\n        if !devices.is_registered(handle.device()) { return Err(J1Error::UnknownDevice); }\n        let record = self.slots[index].record.as_mut().ok_or(J1Error::StaleHandle)?;\n        if record.state != ReservationState::Active { return Err(J1Error::InvalidState); }\n        if record.handler_bound { return Err(J1Error::HandlerBound); }\n        record.handler_bound = true;\n        Ok(super::snapshot::InterruptLeaseSnapshot::from_record(*record, self.tag))\n    }\n    pub(crate) fn release_handler_binding(&mut self, handle: &InterruptHandle) -> Result<()> {\n        let index = self.locate(handle)?;\n        let record = self.slots[index].record.as_mut().ok_or(J1Error::StaleHandle)?;\n        if !record.handler_bound { return Err(J1Error::InvalidState); }\n        record.handler_bound = false;\n        Ok(())\n    }\n    pub fn begin_release(\n")
    txt=txt.replace("        if caller != record.holder {\n            return Err(J1Error::WrongHolder);\n        }", "        if caller != record.holder {\n            return Err(J1Error::WrongHolder);\n        }\n        if record.handler_bound { return Err(J1Error::HandlerBound); }")
    reg.write_text(txt)
handle=repo/"Nebula-Kernel/Source/EUK/src/j1/handle.rs";txt=handle.read_text()
if "registry_tag(&self)" not in txt:
    txt=txt.replace("    pub const fn id(&self) -> InterruptId {", "    pub const fn registry_tag(&self) -> u32 {\n        self.tag\n    }\n    pub const fn id(&self) -> InterruptId {")
handle.write_text(txt)
rec=repo/"Nebula-Kernel/Source/EUK/src/j1/record.rs";txt=rec.read_text()
if "handler_bound" not in txt: txt=txt.replace("    pub(super) vectors: VectorSet,", "    pub(super) vectors: VectorSet,\n    pub(super) handler_bound: bool,");rec.write_text(txt)
regtxt=reg.read_text()
if "handler_bound: false" not in regtxt: reg.write_text(regtxt.replace("            vectors: VectorSet::new(),", "            vectors: VectorSet::new(),\n            handler_bound: false,"))
err=repo/"Nebula-Kernel/Source/EUK/src/j1/error.rs";txt=err.read_text()
if "HandlerBound" not in txt: err.write_text(txt.replace("    WrongHolder,", "    WrongHolder,\n    HandlerBound,"))
mod=repo/"Nebula-Kernel/Source/EUK/src/j1/mod.rs";txt=mod.read_text()
if "pub mod snapshot;" not in txt: mod.write_text(txt.replace("pub mod statistics;", "pub mod statistics;\npub mod snapshot;"))
# kernel feature boundary and build flag, preserving every existing boot-path statement.
k=repo/"Nebula-Kernel/Source/EUK/src/kernel.rs";txt=k.read_text()
if "#[cfg(euk_j2)]" not in txt: txt=txt.replace("#[cfg(euk_j1)]\n#[allow(dead_code)]\nmod j1;", "#[cfg(euk_j1)]\n#[allow(dead_code)]\nmod j1;\n// J2 handler lifecycle adapter; opt-in only and never boot-invoked.\n#[cfg(euk_j2)]\n#[allow(dead_code)]\nmod j2;")
k.write_text(txt)
b=repo/"Nebula-Kernel/Source/EUK/scripts/build.py";txt=b.read_text()
if "--j2" not in txt: txt=txt.replace("p.add_argument('--j1', action='store_true', help='J1: device-bound interrupt-vector allocation; implies --i1; no hardware programming')", "p.add_argument('--j1', action='store_true', help='J1: device-bound interrupt-vector allocation; implies --i1; no hardware programming')\np.add_argument('--j2', action='store_true', help='J2: bind J1 interrupt leases to the existing IRQ handler table; implies --j1; no hardware activation')")
if "if a.j2: a.j1 = True" not in txt: txt=txt.replace("if a.j1: a.i1 = True", "if a.j2: a.j1 = True  # J2 requires J1 lease ownership and the existing IRQ table\nif a.j1: a.i1 = True")
if "euk_j2" not in txt: txt=txt.replace("(['--cfg','euk_j1'] if a.j1 else [])", "(['--cfg','euk_j1'] if a.j1 else []) + (['--cfg','euk_j2'] if a.j2 else [])")
b.write_text(txt)
# Install the deterministic source manifest after the overlay files are present.
manifest_src=stage/"Nebula-Kernel/Source/EUK/J2_MANIFEST.json"; manifest_dst=repo/"Nebula-Kernel/Source/EUK/J2_MANIFEST.json"
if manifest_dst.exists(): raise SystemExit("Refusing to overwrite existing J2 manifest")
shutil.copy2(manifest_src,manifest_dst)
# Add the J1 snapshot API after the record layout has been extended.
snap=repo/"Nebula-Kernel/Source/EUK/src/j1/snapshot.rs"
shutil.copy2(stage/"Nebula-Kernel/Source/EUK/src/j1/snapshot.rs",snap)
print("J2 overlay applied. Run audit_j2.py, test_j2.py, J1/I1/G3/H5 regressions, then default and --j2 builds.")

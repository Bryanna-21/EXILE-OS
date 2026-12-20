#!/usr/bin/env python3
"""Apply the five narrowly scoped G2 integration edits to an EUK checkout.

Run from the repository root:
  python3 Nebula-Kernel/Source/EUK/scripts/apply_g2_overlay.py .
The script validates every anchor before writing and is safe to re-run.
"""
import os
import pathlib
import subprocess
import sys
import tempfile


def replace_once(text: str, old: str, new: str, label: str) -> str:
    if new in text:
        return text
    count = text.count(old)
    if count != 1:
        raise SystemExit(f"{label}: expected exactly one integration anchor, found {count}")
    return text.replace(old, new, 1)


def main() -> None:
    root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else ".").resolve()
    expected_base = "0f0be5e85b44b282ce8c539652666809c29b1176"
    try:
        head = subprocess.run(
            ["git", "rev-parse", "HEAD"], cwd=root, check=True,
            capture_output=True, text=True,
        ).stdout.strip()
    except (FileNotFoundError, subprocess.CalledProcessError) as error:
        raise SystemExit(f"Cannot verify repository HEAD in {root}: {error}")
    if head != expected_base:
        raise SystemExit(
            "G2 overlay requires the F3 integration baseline "
            f"{expected_base}; current HEAD is {head}. Create/use the G2 branch at that exact commit."
        )

    kernel = root / "Nebula-Kernel/Source/EUK/src/kernel.rs"
    build = root / "Nebula-Kernel/Source/EUK/scripts/build.py"
    tests = root / "Nebula-Kernel/Source/EUK/scripts/test.py"
    entry = root / "Nebula-Kernel/Source/EUK/src/e3/vm/entry.rs"
    vm_map = root / "Nebula-Kernel/Source/EUK/src/e3/vm/map.rs"
    for path in (kernel, build, tests, entry, vm_map):
        if not path.is_file():
            raise SystemExit(f"Missing required baseline file: {path}")

    k = kernel.read_text(encoding="utf-8")
    marker = "// G1 native PCI discovery: compiled and run only with --pci."
    start = k.find(marker)
    if start < 0:
        if "mod g2;" not in k:
            raise SystemExit("kernel.rs: G1 integration block not found")
    else:
        end = k.find("\n\nuse core::arch::asm;", start)
        if end < 0:
            raise SystemExit("kernel.rs: expected module block terminator not found")
        block = k[start:end]
        block = block.replace("#[cfg(euk_pci)]", "#[cfg(any(euk_pci, euk_g2))]")
        if "mod g2;" not in block:
            block += (
                "\n// G2 resource/DMA foundation: compiled only by the explicit --g2 build.\n"
                "#[cfg(euk_g2)]\n#[allow(dead_code)]\n#[path = \"g2/mod.rs\"]\nmod g2;\n"
                "#[cfg(euk_g2)]\n#[allow(dead_code)]\nmod dma;"
            )
        k = k[:start] + block + k[end:]

    b = build.read_text(encoding="utf-8")
    b = replace_once(
        b,
        "import argparse, os, pathlib, subprocess\n",
        "import argparse, os, pathlib, shutil, subprocess\n",
        "build.py compiler-selection imports",
    )
    b = replace_once(
        b,
        "rustc = os.environ.get('EUK_RUSTC', 'rustc')",
        "\n".join([
            "rustc = os.environ.get('EUK_RUSTC')",
            "if not rustc:",
            "    if os.name == 'nt' or os.environ.get('MSYSTEM'):",
            "        try:",
            "            rustc = subprocess.run(",
            "                ['rustup', 'which', '--toolchain', '1.91.1-x86_64-pc-windows-gnu', 'rustc'],",
            "                check=True, capture_output=True, text=True,",
            "            ).stdout.strip()",
            "        except (FileNotFoundError, subprocess.CalledProcessError):",
            "            rustc = 'rustc'",
            "    else:",
            "        rustc = 'rustc'",
        ]),
        "build.py pinned Windows rustc selection",
    )
    b = replace_once(
        b,
        "p.add_argument('--pci', action='store_true', help='G1: run opt-in native PCI mechanism #1 discovery and E2 registration on the BSP')\n",
        "p.add_argument('--pci', action='store_true', help='G1: run opt-in native PCI mechanism #1 discovery and E2 registration on the BSP')\n"
        "p.add_argument('--g2', action='store_true', help='G2: compile PCI resource/DMA foundations and run the existing read-only PCI discovery path; no drivers or bus mastering')\n",
        "build.py --g2 argument",
    )
    b = replace_once(
        b,
        "cfg = (['--cfg','euk_pci'] if a.pci else []) +",
        "cfg = (['--cfg','euk_pci'] if (a.pci or a.g2) else []) + (['--cfg','euk_g2'] if a.g2 else []) +",
        "build.py cfg selection",
    )

    t = tests.read_text(encoding="utf-8")
    old_test = (
        "subprocess.run([sys.executable, root / \"scripts/test_pci.py\"], check=True,\n"
        "               env={**os.environ, \"EUK_HOST_RUSTC\": rustc})"
    )
    new_test = old_test + (
        "\n\n# Mission G2: PCI resource ownership, MMIO mapping and DMA safety contracts.\n"
        "subprocess.run([sys.executable, root / \"scripts/test_g2.py\"], check=True,\n"
        "               env={**os.environ, \"EUK_HOST_RUSTC\": rustc})"
    )
    t = replace_once(t, old_test, new_test, "test.py G2 test hook")

    # E3 device-memory leaf: PCD|PWT select the reset PAT's UC entry (index 3).
    e = entry.read_text(encoding="utf-8")
    leaf_anchor = """        Self::parse(raw, 1)
    }
    pub fn table(phys: u64, user: bool) -> Result<Self, EntryError> {"""
    leaf_replacement = """        Self::parse(raw, 1)
    }
    /// Uncached device-memory leaf (PCD|PWT select PAT index 3, UC with the reset PAT).
    pub fn device_leaf(phys: u64, perms: Perms, nx_supported: bool) -> Result<Self, EntryError> {
        let normal = Self::leaf(phys, perms, nx_supported)?;
        Self::parse(normal.raw() | (1 << 3) | (1 << 4), 1)
    }
    pub fn table(phys: u64, user: bool) -> Result<Self, EntryError> {"""
    e = replace_once(e, leaf_anchor, leaf_replacement, "E3 entry device_leaf")
    token_anchor = "#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub struct Entry(u64);"
    token_replacement = """/// Proof that IA32_PAT entry 3 is configured as UC on every CPU using this VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UncachedPatConfigured { _private: () }
impl UncachedPatConfigured {
    /// # Safety
    /// Caller must configure and verify PAT entry 3 as UC on all relevant CPUs.
    pub unsafe fn assume_uc_pat_index3() -> Self { Self { _private: () } }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry(u64);"""
    e = replace_once(e, token_anchor, token_replacement, "E3 PAT policy token")

    m = vm_map.read_text(encoding="utf-8")
    map_anchor = """    pub fn map_4k(
        &mut self,
        v: u64,
        p: u64,
        perms: Perms,
        ownership: MapOwnership,
    ) -> Result<(), VmError> {
        self.ensure_active()?;"""
    if "use super::{" in m and "entry::{Entry, UncachedPatConfigured}" not in m:
        m = m.replace("    entry::Entry,", "    entry::{Entry, UncachedPatConfigured},", 1)
    map_replacement = """    pub fn map_4k(
        &mut self, v: u64, p: u64, perms: Perms, ownership: MapOwnership,
    ) -> Result<(), VmError> {
        self.map_4k_kind(v, p, perms, ownership, false)
    }
    /// Maps a borrowed device frame with PCD|PWT (PAT index 3 is UC).
    pub fn map_4k_device(
        &mut self, v: u64, p: u64, perms: Perms, ownership: MapOwnership,
        _pat: &UncachedPatConfigured,
    ) -> Result<(), VmError> {
        self.map_4k_kind(v, p, perms, ownership, true)
    }
    fn map_4k_kind(
        &mut self, v: u64, p: u64, perms: Perms, ownership: MapOwnership, device_memory: bool,
    ) -> Result<(), VmError> {
        self.ensure_active()?;
        if device_memory && (perms.user || perms.execute || !matches!(ownership, MapOwnership::Borrowed)) {
            return Err(VmError::Permission);
        }"""
    m = replace_once(m, map_anchor, map_replacement, "E3 map_4k device variant")
    leaf_old = """        let leaf = match Entry::leaf(p, perms, self.config.nx_supported) {
            Ok(e) => e.raw(),
            Err(_) => return self.abort_transaction(VmError::Permission),
        };"""
    leaf_new = """        let encoded_leaf = if device_memory {
            Entry::device_leaf(p, perms, self.config.nx_supported)
        } else {
            Entry::leaf(p, perms, self.config.nx_supported)
        };
        let leaf = match encoded_leaf {
            Ok(e) => e.raw(),
            Err(_) => return self.abort_transaction(VmError::Permission),
        };"""
    m = replace_once(m, leaf_old, leaf_new, "E3 leaf encoding selection")

    # Prepare all replacement files before mutating any original file.
    staged = []
    try:
        for path, content in ((kernel, k), (build, b), (tests, t), (entry, e), (vm_map, m)):
            fd, name = tempfile.mkstemp(prefix=path.name + ".g2-", dir=path.parent)
            with os.fdopen(fd, "w", encoding="utf-8", newline="") as stream:
                stream.write(content)
            staged.append((pathlib.Path(name), path))
        for temp_path, destination in staged:
            os.replace(temp_path, destination)
    finally:
        for temp_path, _ in staged:
            if temp_path.exists():
                temp_path.unlink()
    print("G2 integration applied: kernel.rs, build.py, test.py, e3/vm/entry.rs, e3/vm/map.rs")
    print("Default boot behavior remains unchanged; use build.py --g2 explicitly.")


if __name__ == "__main__":
    main()

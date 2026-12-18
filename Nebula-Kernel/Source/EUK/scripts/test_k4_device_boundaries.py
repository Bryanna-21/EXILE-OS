#!/usr/bin/env python3
"""Focused host and no_std tests for K4 I1-backed device boundaries."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
MODULES = {
    "e2_device_id": "src/e2/device_id.rs",
    "g2_resource": "src/g2/resource.rs",
    "i1_error": "src/i1/error.rs",
    "i1_generation": "src/i1/generation.rs",
    "i1_address_range": "src/i1/address_range.rs",
    "i1_resource_kind": "src/i1/resource_kind.rs",
    "i1_validation": "src/i1/validation.rs",
    "i1_resource": "src/i1/resource.rs",
    "i1_types": "src/i1/types.rs",
    "i1_reservation": "src/i1/reservation.rs",
    "dma": "src/dma.rs",
    "k4_device_admission": "src/k4/device_admission.rs",
    "k4_device_capabilities": "src/k4/device_capabilities.rs",
    "k4_mmio_ownership": "src/k4/mmio_ownership.rs",
    "k4_dma_policy": "src/k4/dma_policy.rs",
    "k4_driver_lifecycle": "src/k4/driver_lifecycle.rs",
    "k4_driver_fault": "src/k4/driver_fault.rs",
}


def rust_path(path: Path) -> str:
    resolved = path.resolve()
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run(
            [cygpath, "-m", str(resolved)],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
    return resolved.as_posix()


def declarations(dma_override: Path | None = None) -> str:
    paths = {name: rust_path(ROOT / rel) for name, rel in MODULES.items()}
    if dma_override is not None:
        paths["dma"] = rust_path(dma_override)
    out = (
        f'#[path="{paths["e2_device_id"]}"] pub mod e2_device_id;\n'
        "pub mod e2 { pub use crate::e2_device_id as device_id; }\n"
        "pub mod pci { #[derive(Clone, Copy, Debug, PartialEq, Eq)] "
        "pub enum BarKind { IoPort, Memory32, MemoryBelow1M, Memory64 } }\n"
        f'#[path="{paths["g2_resource"]}"] pub mod g2_resource;\n'
        "pub mod g2 {\n"
        "  pub use crate::g2_resource as resource;\n"
        "  pub mod mmio {\n"
        "    #[derive(Clone, Copy, Debug, PartialEq, Eq)]\n"
        "    pub enum MmioError { Backend }\n"
        "    pub trait MmioPageMapper {\n"
        "      fn map_device_page(&mut self, virtual_address: u64, physical_address: u64) -> Result<(), MmioError>;\n"
        "      fn unmap_device_page(&mut self, virtual_address: u64) -> Result<(), MmioError>;\n"
        "    }\n"
        "  }\n"
        "  pub mod bar {\n"
        "    use crate::g2::resource::ResourceError;\n"
        "    #[derive(Clone, Copy, Debug, PartialEq, Eq)]\n"
        "    pub enum BarError { InvalidIndex, MissingUpperDword, UnexpectedUpperDword, "
        "ReservedType, EmptyMask, NonPowerOfTwoSize, MisalignedBase, Overflow, "
        "TypeMismatch, Resource(ResourceError) }\n"
        "  }\n"
        "}\n"
        "pub mod i1 {\n"
        f'  #[path="{paths["i1_error"]}"] pub mod error;\n'
        f'  #[path="{paths["i1_generation"]}"] pub mod generation;\n'
        f'  #[path="{paths["i1_address_range"]}"] pub mod address_range;\n'
        f'  #[path="{paths["i1_resource_kind"]}"] pub mod resource_kind;\n'
        f'  #[path="{paths["i1_validation"]}"] pub mod validation;\n'
        f'  #[path="{paths["i1_resource"]}"] pub mod resource;\n'
        f'  #[path="{paths["i1_types"]}"] pub mod types;\n'
        f'  #[path="{paths["i1_reservation"]}"] pub mod reservation;\n'
        "}\n"
        f'#[path="{paths["dma"]}"] pub mod dma;\n'
        "pub mod k4 {\n"
        f'  #[path="{paths["k4_device_admission"]}"] pub mod device_admission;\n'
        f'  #[path="{paths["k4_device_capabilities"]}"] pub mod device_capabilities;\n'
        f'  #[path="{paths["k4_mmio_ownership"]}"] pub mod mmio_ownership;\n'
        f'  #[path="{paths["k4_dma_policy"]}"] pub mod dma_policy;\n'
        f'  #[path="{paths["k4_driver_lifecycle"]}"] pub mod driver_lifecycle;\n'
        f'  #[path="{paths["k4_driver_fault"]}"] pub mod driver_fault;\n'
        "}\n"
    )
    return out


def main() -> None:
    rustc = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")
    if not rustc:
        raise SystemExit("rustc not found; activate the pinned Rust 1.91.1 toolchain")
    filters = (
        "k4::device_admission::tests",
        "k4::device_capabilities::tests",
        "k4::mmio_ownership::tests",
        "k4::dma_policy::tests",
        "k4::driver_lifecycle::tests",
        "k4::driver_fault::tests",
    )
    with tempfile.TemporaryDirectory(prefix="euk-k4-device-boundaries-") as temporary:
        out = Path(temporary)
        dma_source = (ROOT / MODULES["dma"]).read_text(encoding="utf-8")
        dma_source = dma_source.replace("#![no_std]\n", "", 1)
        if "#![no_std]" in dma_source:
            raise SystemExit("failed to remove the crate-level no_std attribute from the included DMA module")
        dma_copy = out / "dma.rs"
        dma_copy.write_text(dma_source, encoding="utf-8")
        source = declarations(dma_copy)
        host_root = out / "k4_device_tests.rs"
        host_root.write_text("#![allow(dead_code, unused_imports, unused_variables)]\n" + source, encoding="utf-8")
        binary = out / ("k4-device-tests.exe" if os.name == "nt" else "k4-device-tests")
        flags = ["-D", "warnings", "-A", "dead_code", "-A", "unused_imports", "-A", "unused_variables"]
        subprocess.run(
            [rustc, "--edition=2024", "--test", *flags, str(host_root), "-o", str(binary)],
            check=True,
        )
        listing = subprocess.run(
            [str(binary), "--list", "--format=terse"], check=True,
            capture_output=True, text=True,
        ).stdout
        for prefix in filters:
            count = sum(line.startswith(prefix + "::") for line in listing.splitlines())
            if count == 0:
                raise SystemExit("missing K4 device-boundary test group: " + prefix)
            subprocess.run(
                [str(binary), prefix, "--test-threads=1"],
                check=True, env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
            )

        nostd_root = out / "k4_device_nostd.rs"
        nostd_root.write_text("#![no_std]\n#![allow(dead_code, unused_imports, unused_variables)]\n" + source, encoding="utf-8")
        subprocess.run(
            [rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
             *flags, str(nostd_root), "-o", str(out / "k4-device.rmeta")],
            check=True,
        )
    print("K4 device admission/capability/MMIO/DMA/driver host tests and no_std compile passed.", flush=True)


if __name__ == "__main__":
    main()

# EUK Mission G2 — PCI Resource Management & DMA Foundation

This is a source-only overlay for the current F3 integration baseline, which already contains G1:

- Branch: `euk/mission-g2-pci-resources`
- Base commit: `0f0be5e85b44b282ce8c539652666809c29b1176`
- Preserved G1 commit: `80a6929b735d73f8e3b95f01b9536c8a4a3079dc`
- Repository: `Bryanna-21/EXILE-OS`

## What it adds

- Strict BAR size-mask decoding for I/O, 32-bit, below-1MiB and paired 64-bit BARs.
- A reversible BAR-probe protocol that requires an explicit unsafe quiescence token. No automatic probe backend is provided or run during discovery.
- Checked half-open MMIO and I/O-port ranges, overlap detection, fixed-capacity ownership, generation-checked release and all-or-nothing batch reservation.
- An E3 adapter using the repository's transactional `PageTableVm::map_4k_device` and `unmap_4k` operations. Device mappings are supervisor, writable, readable, NX and use PCD|PWT; an unsafe `UncachedPatConfigured` proof token is required to establish PAT entry 3 as UC on every CPU. Physical BAR pages are borrowed, never returned to the RAM allocator.
- DMA allocations that distinguish CPU physical addresses from device-visible addresses, validate the entire exposed allocation against alignment/address/boundary constraints, require CPU-side zeroing, and preserve ownership on release failure.
- MMIO mapping handles that prevent duplicate mapping and retain exact partial-map state so failed rollback/unmap operations can be retried safely.
- An explicit device-preparation state machine. Bus mastering is denied by this foundation and is never enabled automatically.
- Mock hardware boundaries and host tests.

## Apply the overlay

First ensure the clean worktree is on `euk/mission-g2-pci-resources` at the exact F3 base commit above. Extract this ZIP directly into the repository root, preserving its directory structure, then run:

```sh
python3 ExileKernel/scripts/apply_g2_overlay.py .
```

The installer refuses to run unless `git rev-parse HEAD` matches the F3 base commit. It makes five small, anchored integration edits to `ExileKernel/src/kernel.rs`, `ExileKernel/scripts/build.py`, `ExileKernel/scripts/test.py`, `ExileKernel/src/e3/vm/entry.rs`, and `ExileKernel/src/e3/vm/map.rs`. It is idempotent and validates all anchors before writing.

Run the existing regression suite:

```sh
python3 ExileKernel/scripts/test.py
```

Build the opt-in G2 image (this also compiles and runs the existing read-only G1 PCI discovery path):

```sh
python3 ExileKernel/scripts/build.py --g2 --test-exit --output build/g2-pci-resources
```

On Windows/Git Bash, the build script automatically selects the pinned `1.91.1-x86_64-pc-windows-gnu` compiler through rustup unless `EUK_RUSTC` is explicitly set. The G2 host-test harness converts MSYS paths with `cygpath -m` before embedding them in Rust `#[path]` attributes. The ordinary build and default boot path remain unchanged. The `--g2` option is added by the installer; it does not exist before the overlay is applied. `--g2` does not size BARs, map MMIO at runtime, allocate real DMA, start drivers, or enable bus mastering.

## Archive layout note

The archive has exactly 20 entries: 15 persistent repository files and five short, transient integration patch notes under `__g2_overlay__/`. The installer removes the transient directory after successful application. The 20-file repository change set is 15 new persistent files plus five existing integration files it edits.

## Safety boundary

A BAR size cannot be inferred from G1's read-only BAR base/type inventory. The new probe contract therefore requires an explicit quiescence token and a backend whose saved state includes the command register and touched BARs. A concrete hardware probing backend is intentionally not installed. Similarly, DMA uses a mockable allocation interface; there is no claim of IOMMU protection, cache-coherency management, or physical-device DMA validation.

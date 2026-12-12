# J2 integration

J1 PR #115 was merged into `main` by merge commit `a34926b4ea4c7e4177184e71d9879b40a363df82`. J2 is based on that exact commit. The `--j2` flag implies `--j1`, which already implies `--i1` and G3. `kernel.rs` declares `mod j2` only under `#[cfg(euk_j2)]`. The normal build has no J2 cfg and no boot-path call.

The IRQ table remains `ExileKernel/src/irq.rs`. J2 does not alter IRQ dispatch, the trap path, controllers, IDT, or hardware setup.

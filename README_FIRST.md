# EUK H3 — Apply and push

**Target:** `Bryanna-21/EXILE-OS`, branch `main`, base commit
`006f43dde59ced0eab7100b1569ca717884bb486`.

1. Extract this ZIP into the root of a clean checkout at that exact base commit.
   Allow the `ExileKernel` and `.github` folders to merge; this archive does not contain
   replacements for H1, H2, `Kernel/`, or the default boot path.
2. From the repository root, apply the guarded integration patch. The patcher checks
   the Git blob IDs of all four integration targets against the verified base commit,
   normalizing Windows CRLF line endings; it refuses to write if the checkout differs:

   ```powershell
   python ExileKernel/scripts/apply_h3.py
   ```

3. Run the Python checks:

   ```powershell
   python ExileKernel/scripts/audit_h3.py
   python ExileKernel/scripts/test_apply_h3.py
   ```

4. With the pinned Rust 1.91.1 host toolchain available, run:

   ```powershell
   python ExileKernel/scripts/test_h3.py
   python ExileKernel/scripts/test_f4.py
   python ExileKernel/scripts/test.py
   ```

5. Review the diff, then create a branch and push it. The patcher does not commit or push:

   ```powershell
   git switch -c delivery/euk-h3-memory-reclamation-2026-12-07
   git diff --check
   git status --short
   git add ExileKernel/src/h3 ExileKernel/scripts/apply_h3.py ExileKernel/scripts/audit_h3.py ExileKernel/scripts/test_apply_h3.py ExileKernel/scripts/test_h3.py ExileKernel/scripts/test.py ExileKernel/scripts/test_f4.py ExileKernel/src/kernel.rs .github/workflows/euk-u2.yml H3_ARCHITECTURE.md H3_KERNEL_INTEGRATION.patch H3_REPOSITORY_INTEGRATION.md H3_MANIFEST.json H3_SHA256SUMS.txt DELIVERY_REPORT.md README_FIRST.md
   git commit -m "Add H3 physical memory reclamation overlay"
   git push -u origin delivery/euk-h3-memory-reclamation-2026-12-07
   ```

The workflow runs H3 audit, patcher tests, H2/H3 host tests and warnings-denied
`no_std` validation. The archive's Python checks do not substitute for the Rust or
QEMU checks.

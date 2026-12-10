EUK H5 COMPLETE IMPLEMENTATION OVERLAY
======================================

Verified repository baseline:
  main = 706a0e8dab5f0c0bbb1c8b100d09f2e78b473f91

Prepared review branch:
  origin/delivery/euk-h5-complete-implementation-2026-12-10
  (verified to point to the same baseline)

This is a repository-relative overlay, not a full repository archive. It does
not contain .git, build outputs, caches, or unrelated files.

1. Start from the repository and verify the baseline.

   PowerShell:
     git fetch origin
     if ((git rev-parse origin/main).Trim() -ne "706a0e8dab5f0c0bbb1c8b100d09f2e78b473f91") {
       throw "origin/main moved; stop and rebuild against the new baseline."
     }
     git switch --track -c delivery/euk-h5-complete-implementation-2026-12-10 origin/delivery/euk-h5-complete-implementation-2026-12-10
     if ((git rev-parse HEAD).Trim() -ne "706a0e8dab5f0c0bbb1c8b100d09f2e78b473f91") {
       throw "The review branch is not at the verified baseline."
     }

   Git Bash:
     git fetch origin
     test "$(git rev-parse origin/main)" = "706a0e8dab5f0c0bbb1c8b100d09f2e78b473f91"
     git switch --track -c delivery/euk-h5-complete-implementation-2026-12-10 origin/delivery/euk-h5-complete-implementation-2026-12-10
     test "$(git rev-parse HEAD)" = "706a0e8dab5f0c0bbb1c8b100d09f2e78b473f91"

2. Extract this ZIP at the repository root, preserving all relative paths.
   Check `git status --short` before extraction and review it afterwards.

3. Verify SHA-256 checksums.

   PowerShell:
     Get-Content SHA256SUMS.txt | ForEach-Object {
       $parts = $_ -split '\s+', 2
       if ($parts.Count -ne 2) { throw "Invalid checksum line: $_" }
       $actual = (Get-FileHash -LiteralPath $parts[1] -Algorithm SHA256).Hash.ToLower()
       if ($actual -ne $parts[0]) { throw "Checksum mismatch: $($parts[1])" }
     }

   Git Bash:
     sha256sum -c SHA256SUMS.txt

4. Apply the opt-in integration edits.

   PowerShell (no Python required for this step):
     powershell -NoProfile -ExecutionPolicy Bypass -File ExileKernel/scripts/apply_h5.ps1

   Python alternative:
     python3 ExileKernel/scripts/apply_h5.py

   Both scripts are guarded and idempotent. They modify only:
     ExileKernel/src/kernel.rs
     ExileKernel/scripts/build.py

5. Run validation where the pinned toolchain is available:
     python3 ExileKernel/scripts/audit_h5.py
     python3 ExileKernel/scripts/test_h5.py
     python3 ExileKernel/scripts/test_h5_integration.py
     python3 ExileKernel/scripts/test_h5_recovery.py
     python3 ExileKernel/scripts/test_h5_nostd.py
     python3 ExileKernel/scripts/audit_h1.py
     python3 ExileKernel/scripts/audit_h2.py
     python3 ExileKernel/scripts/test_h2.py
     python3 ExileKernel/scripts/audit_h3.py
     python3 ExileKernel/scripts/test_h3.py
     python3 ExileKernel/scripts/test_h4.py
     python3 ExileKernel/scripts/test_h4_failure_recovery.py
     python3 ExileKernel/scripts/test_h4_nostd.py
     python3 ExileKernel/scripts/build.py --output ExileKernel/build/h5-default --test-exit
     python3 ExileKernel/scripts/build.py --output ExileKernel/build/h5-opt-in --h5

   GitHub Actions workflow: .github/workflows/euk-h5.yml

6. Review the diff and ensure protected paths remain unchanged:
     Kernel/
     ExileKernel/src/frame_alloc.rs
     ExileKernel/src/h2/
     ExileKernel/src/h3/
     ExileKernel/src/h4/

7. Review `git status --short`, then stage only these paths. Do not use
   `git add .`:

     git add .github/workflows/euk-h5.yml
     git add ExileKernel/docs/H5_*
     git add ExileKernel/scripts/apply_h5.py ExileKernel/scripts/apply_h5.ps1
     git add ExileKernel/scripts/audit_h5.py
     git add ExileKernel/scripts/test_h5.py
     git add ExileKernel/scripts/test_h5_integration.py
     git add ExileKernel/scripts/test_h5_recovery.py
     git add ExileKernel/scripts/test_h5_nostd.py
     git add ExileKernel/src/h5
     git add ExileKernel/src/kernel.rs ExileKernel/scripts/build.py
     git add README_FIRST.txt FILE_INVENTORY.txt SHA256SUMS.txt

   Then run:
     git diff --cached --check
     git diff --cached --stat
     git status --short

   Inspect the complete staged diff and confirm protected paths are absent.

8. Commit and push only after reviewing the complete diff and CI results:
     git commit -m "EUK H5 bounded pressure coordination"
     git push -u origin delivery/euk-h5-complete-implementation-2026-12-10

H5 is explicitly driven and opt-in. No background worker, SMP guarantee,
QEMU boot result, or hardware validation is claimed by this package.

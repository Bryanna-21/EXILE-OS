EXILE OS — EUK MISSION C5 SMP PACKAGE

This is a controlled replacement/update package for the existing ExileKernel SMP implementation.
Do not extract it into the original working tree or into another mission's worktree.
Use a clean, dedicated branch based on the latest origin/main.

1. From Git Bash, enter the existing EXILE-OS repository (the original worktree is only used to create a separate worktree):
     cd ~/Downloads/EXILE-OS
     git fetch origin
     git worktree add -b euk/mission-c5-smp ../EXILE-OS-MISSION-C5 origin/main
     cd ../EXILE-OS-MISSION-C5
2. Extract this ZIP at the new worktree root:
     unzip -o ~/Downloads/euk-c5-ready.zip -d .
3. Confirm the branch and scope:
     git branch --show-current
     git status --short

If `euk/mission-c5-smp` already exists, choose a new branch name. Do not force-reset or reuse an existing worktree. The original EXILE-OS, Mission B, and A1/E2 workspaces remain untouched.

Validation from ExileKernel/ (Rust 1.91.1, x86_64-unknown-none, GCC/binutils, GRUB and QEMU required):
  python3 -m py_compile scripts/build.py scripts/test.py scripts/boot_test.py
  python3 scripts/test.py
  python3 scripts/boot_test.py

The package deliberately defers AVX. The current interrupt entry saves x87/SSE with FXSAVE/FXRSTOR, which is not sufficient to preserve YMM upper halves. Do not re-enable AVX until interrupt entry uses complete XSAVE/XRSTOR state handling and YMM preservation tests pass.

After validation, from the repository root:
  git diff --check
  git status --short
  git diff --stat
  git add ExileKernel/src/smp ExileKernel/src/kernel.rs ExileKernel/src/arch/x86_64/entry.S ExileKernel/src/irq.rs ExileKernel/src/sched.rs ExileKernel/src/dispatch.rs ExileKernel/scripts/build.py ExileKernel/scripts/test.py ExileKernel/scripts/boot_test.py ExileKernel/docs/MISSION_C5_INTEGRATION.md C5_INTEGRATION_README.txt C5_SHA256SUMS.txt logs/pc-1cpu.log logs/pc-2cpu.log logs/pc-4cpu.log logs/q35-2cpu.log logs/q35-4cpu.log logs/x2apic-refusal.log
  git diff --cached --check
  git diff --cached --stat

Inspect the staged files before committing. Commit and push only after all required tests pass:
  git commit -m "Integrate EUK SMP subsystem"
  git push -u origin HEAD

IMPORTANT:
- Logs in this archive are historical supplied evidence, not independently reproduced validation.
- A host test pass is not a bare-metal build or QEMU boot pass.
- No physical-hardware validation is claimed.
- Preserve Kernel/ (SerenityOS), existing A1/E2 work, Mission B, and other worktrees.
- See ExileKernel/docs/MISSION_C5_INTEGRATION.md for the technical safety correction and validation limits.

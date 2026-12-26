EXILE-OS Built Files & Branch Patches
====================================

Contents:
- files/          Drop-in built files matching the EXILE-OS repo layout (all 5 branches combined; no conflicts).
- patches/        Git patches (one per branch) to create & push clean separate branches/PRs.
- apply-and-push.sh   Optional helper script to apply patches onto your local EXILE-OS clone.

Quick option (one commit / unzip directly):
  unzip -o exile-os-built-branches.zip "files/*" -d /tmp/exile-drop
  cp -r /tmp/exile-drop/files/* /path/to/EXILE-OS/

Clean PR option (separate branches matching original commits):
  ./apply-and-push.sh /path/to/EXILE-OS
  (Applies patches to local branches; uncomment git push lines or push manually.)

Branches included:
1. fix/service-manager-clang-format-18       (base: main)  Fixes main's clang-format 18 CI failure
2. delivery/nebula-process-hardware-2026-12-25 (base: main) PR #421 conflict-resolved (9 EUK/G5 files only)
3. feat/service-manager-lifecycle-and-tests  (base: fix/service-manager-clang-format-18)
4. feat/storage-gpt-writer-and-check         (base: main)  GPT formatter, verifier, primary/backup repair
5. feat/package-manager-core                 (base: main)  Standalone epkg core, SHA-256, CLI, tests

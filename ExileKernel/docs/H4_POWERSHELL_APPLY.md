# Applying the H4 overlay from PowerShell

The overlay is intended for the branch delivery/euk-h4-teardown-integration-2026-12-08 and the baseline 750acc55ace35618798dd47625f59518f8747bc0.

1. Clone the repository and check out the target branch.
2. Confirm that the baseline is an ancestor of the checked-out commit.
3. Extract the ZIP only through the provided apply_h4.ps1 script.
4. Review git status and git diff. The script refuses paths outside the H4 allowlist and never writes Kernel/, Cargo.toml or .git/.
5. Run the H4 static audit, H4 host tests, and the existing regression scripts before creating any local commit.

Example:

    .\ExileKernel\scripts\apply_h4.ps1 -Repository . -Archive .\EUK-H4-TEARDOWN-INTEGRATION-COMPLETE.zip

The script does not push, merge or change branches. Do not merge the H4 branch into main without explicit authorization.

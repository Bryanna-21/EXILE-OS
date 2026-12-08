[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][string]$Repository,
    [Parameter(Mandatory=$true)][string]$Archive
)
$ErrorActionPreference = "Stop"
$RepoPath = (Resolve-Path $Repository).Path
$ArchivePath = (Resolve-Path $Archive).Path
$Branch = "delivery/euk-h4-teardown-integration-2026-12-08"
$Baseline = "750acc55ace35618798dd47625f59518f8747bc0"

$CurrentBranch = (& git -C $RepoPath branch --show-current).Trim()
if ($CurrentBranch -ne $Branch) {
    throw "Refusing to apply H4 on '$CurrentBranch'; expected '$Branch'."
}
& git -C $RepoPath merge-base --is-ancestor $Baseline HEAD
if ($LASTEXITCODE -ne 0) { throw "The required H4 baseline is not an ancestor of HEAD." }

$ApplyScript = Join-Path $RepoPath "ExileKernel/scripts/apply_h4.py"
if (-not (Test-Path $ApplyScript)) { throw "Missing ExileKernel/scripts/apply_h4.py" }
& python $ApplyScript --repo $RepoPath --archive $ArchivePath
if ($LASTEXITCODE -ne 0) { throw "H4 overlay application failed." }

& python (Join-Path $RepoPath "ExileKernel/scripts/audit_h4.py")
if ($LASTEXITCODE -ne 0) { throw "H4 static audit failed after application." }
Write-Host "H4 overlay applied and statically audited. Review git diff before committing."

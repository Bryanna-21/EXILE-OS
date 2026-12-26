$ErrorActionPreference = "Stop"

$path = "ExileKernel/src/e4/address_space.rs"
$src = [IO.File]::ReadAllText($path)

$old = "    /// Safe to call again after a failure: every step is idempotent."
$new = "    /// Recoverable partial-cleanup failures may be retried while the VM remains usable."

if ([regex]::Matches($src, [regex]::Escape($old)).Count -ne 1) {
    throw "Expected destroy documentation exactly once. No write performed."
}

$backup = "$path.before-destroy-doc-fix-$(Get-Date -Format 'yyyyMMdd-HHmmss').bak"
Copy-Item -LiteralPath $path -Destination $backup

$src = $src.Replace($old, $new)
[IO.File]::WriteAllText($path, $src, (New-Object System.Text.UTF8Encoding($false)))

Write-Host "Destroy documentation corrected."
Write-Host "Backup: $backup"

$testPath = "ExileKernel/src/e4/tests.rs"
$testSrc = [IO.File]::ReadAllText($testPath)
$testUpdated = [regex]::Replace(
    $testSrc,
    '\}\r?\n(#\[test\]\r?\nfn demand_fill_failures_are_fatal_and_leave_no_residue)',
    "}`r`n`r`n`$1",
    1
)

if ($testUpdated -eq $testSrc) {
    throw "Test separator not found; documentation change is already saved, but no test formatting change was made."
}

$testBackup = "$testPath.before-test-spacing-$(Get-Date -Format 'yyyyMMdd-HHmmss').bak"
Copy-Item -LiteralPath $testPath -Destination $testBackup
[IO.File]::WriteAllText($testPath, $testUpdated, (New-Object System.Text.UTF8Encoding($false)))

Write-Host "Test spacing corrected."
Write-Host "Backup: $testBackup"

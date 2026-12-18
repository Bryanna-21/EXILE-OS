$ErrorActionPreference = 'Stop'

$ExileKernel = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Repository = (Resolve-Path (Join-Path $ExileKernel '..')).Path
$KernelPath = Join-Path $ExileKernel 'src\kernel.rs'
$BuildPath = Join-Path $ExileKernel 'scripts\build.py'
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function Update-Once([string]$Path, [string]$Pattern, [string]$Replacement, [string]$Description) {
    $Original = [System.IO.File]::ReadAllText($Path)
    $Normalized = $Original.Replace("`r`n", "`n")
    if ($Normalized.Contains($Replacement)) {
        return
    }
    $Matches = [regex]::Matches($Normalized, $Pattern)
    if ($Matches.Count -ne 1) {
        throw "Expected exactly one $Description anchor in $Path; found $($Matches.Count). No safe edit applied."
    }
    $Regex = [regex]::new($Pattern)
    $Updated = $Regex.Replace($Normalized, [System.Text.RegularExpressions.MatchEvaluator]{ param($m) $m.Value + $Replacement }, 1)
    $Newline = if ($Original.Contains("`r`n")) { "`r`n" } else { "`n" }
    [System.IO.File]::WriteAllText($Path, $Updated.Replace("`n", $Newline), $Utf8NoBom)
}

Update-Once $KernelPath '(?m)#\[cfg\(euk_h4\)\]\n#\[allow\(dead_code\)\]\nmod h4;\n' "// H5 pressure coordination is opt-in and explicitly driven; never boot-invoked.`n#[cfg(euk_h5)]`n#[allow(dead_code)]`nmod h5;`n" 'H4 module declaration'
Update-Once $BuildPath "(?m)^p\.add_argument\('--h4', action='store_true', help='compile the opt-in H4 ownership-safe teardown integration \(cfg euk_h4\); never activates teardown at boot'\)`n" "p.add_argument('--h5', action='store_true', help='compile the opt-in H5 bounded pressure coordinator (cfg euk_h5); no worker is scheduled at boot')`n" 'H4 build argument'
Update-Once $BuildPath "(?m)^cfg = .*\(\['--cfg','euk_d6'\] if a\.d6 else \[\]\)" " + (['--cfg','euk_h5'] if a.h5 else [])" 'build cfg list'

Write-Host 'H5 opt-in integration applied. Default boot path remains unchanged.'

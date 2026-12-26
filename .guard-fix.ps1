$ErrorActionPreference = 'Stop'

$files = @{
    Space = 'ExileKernel/src/e3/vm/space.rs'
    Address = 'ExileKernel/src/e4/address_space.rs'
    Unmapping = 'ExileKernel/src/e4/unmapping.rs'
}

$src = @{}
foreach ($key in $files.Keys) {
    $src[$key] = [System.IO.File]::ReadAllText(
        (Join-Path (Get-Location) $files[$key])
    )
}

function Replace-Once([string]$text, [string]$pattern, [string]$replacement, [string]$label) {
    $matches = [regex]::Matches($text, $pattern)
    if ($matches.Count -ne 1) {
        throw "$label`: expected exactly one match; found $($matches.Count). No files written."
    }
    return [regex]::Replace($text, $pattern, [System.Text.RegularExpressions.MatchEvaluator]{
        param($m)
        $replacement
    }, 1)
}

# F3: read-only query for an existing guard reservation.
$src.Space = Replace-Once $src.Space `
    '(?m)^    pub fn release_guard\(&mut self, start: u64\) -> Result<\(\), VmError> \{\r?\n        if !self\.active \{\r?\n            return Err\(VmError::Inactive\);\r?\n        \}\r?\n        self\.guards\.remove\(start\)\.map_err\(\|_\| VmError::NotMapped\)\r?\n    \}' `
    @'
    pub fn release_guard(&mut self, start: u64) -> Result<(), VmError> {
        if !self.active {
            return Err(VmError::Inactive);
        }
        self.guards.remove(start).map_err(|_| VmError::NotMapped)
    }

    /// Returns whether a guard reservation with this exact start still exists.
    pub fn guard_reserved(&self, start: u64) -> bool {
        self.guards.iter().any(|guard| guard.start == start)
    }
'@ 'F3 release_guard insertion'

# F4: shared retry-safe guard release helper.
$src.Address = Replace-Once $src.Address `
    '(?m)^    /// Releases every mapping, frame, guard and table and ends the space.s life\.$' `
    @'
    /// Releases a guard reservation if it is still present.
    ///
    /// This is retry-safe: a previous cleanup attempt may already have
    /// released the reservation while retaining the region metadata.
    pub(super) fn release_guard_if_reserved(
        &mut self,
        start: u64,
    ) -> Result<(), E4Error> {
        if self.vm.guard_reserved(start) {
            self.vm.release_guard(start).map_err(E4Error::Vm)?;
        }
        Ok(())
    }

    /// Releases every mapping, frame, guard and table and ends the space's life.
'@ 'F4 helper insertion'

$src.Address = Replace-Once $src.Address `
    '(?m)^            if let Some\(r\) = self\.regions\.at\(i\)\.filter\(\|r\| r\.is_guard\(\)\) \{\r?\n                let _ = self\.vm\.release_guard\(r\.range\.start\(\)\);\r?\n            \}' `
    @'
            let guard_start = self
                .regions
                .at(i)
                .filter(|r| r.is_guard())
                .map(|r| r.range.start());
            if let Some(start) = guard_start {
                if let Err(e) = self.release_guard_if_reserved(start) {
                    self.degraded = true;
                    return Err(e);
                }
            }
'@ 'destroy guard cleanup'

# F4: propagate guard cleanup failures before removing region metadata.
$src.Unmapping = Replace-Once $src.Unmapping `
    '(?m)^                self\.release_guards\(range\);$' `
    @'
                if let Err(e) = self.release_guards(range) {
                    self.mark_degraded();
                    return Err(e);
                }
'@ 'unmap guard cleanup call'

$src.Unmapping = Replace-Once $src.Unmapping `
    '(?ms)^    fn release_guards\(&mut self, range: VaRange\) \{\r?\n.*?^    \}' `
    @'
    fn release_guards(&mut self, range: VaRange) -> Result<(), E4Error> {
        for i in 0..self.regions.len() {
            let guard_start = self
                .regions
                .at(i)
                .filter(|r| r.is_guard() && range.contains_range(r.range))
                .map(|r| r.range.start());
            if let Some(start) = guard_start {
                self.release_guard_if_reserved(start)?;
            }
        }
        Ok(())
    }
'@ 'release_guards implementation'

# All exact-match checks have passed. Back up and write only now.
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
foreach ($key in $files.Keys) {
    $path = Join-Path (Get-Location) $files[$key]
    Copy-Item $path "$path.before-guard-fix-$stamp.bak"
}

$utf8 = New-Object System.Text.UTF8Encoding($false)
foreach ($key in $files.Keys) {
    [System.IO.File]::WriteAllText(
        (Join-Path (Get-Location) $files[$key]),
        $src[$key],
        $utf8
    )
}

Write-Host 'Guard cleanup changes applied to all three files.'
Write-Host "Backup timestamp: $stamp"

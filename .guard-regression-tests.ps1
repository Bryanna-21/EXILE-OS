$ErrorActionPreference = "Stop"

$path = Join-Path (Get-Location) "ExileKernel/src/e4/tests.rs"
if (!(Test-Path -LiteralPath $path)) {
    throw "F4 test file not found. No changes made."
}

$src = [IO.File]::ReadAllText($path)
$anchor = "#[test]`nfn demand_fill_failures_are_fatal_and_leave_no_residue() {"

if ([regex]::Matches($src, [regex]::Escape($anchor)).Count -ne 1) {
    throw "Expected exactly one test insertion anchor. No changes made."
}

$insert = @'
#[test]
fn unmap_guard_succeeds_if_f3_reservation_was_already_released() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();

        s.map_guarded_stack(0x20_0000, 4, 2, Backing::Demand)
            .unwrap();

        // Simulate a previous cleanup attempt releasing F3's reservation.
        s.vm_mut().release_guard(0x1f_e000).unwrap();
        assert!(!s.vm().guard_reserved(0x1f_e000));

        // F4 must recognize that the reservation is already gone.
        s.unmap_region(0x1f_e000).unwrap();

        assert!(s.regions().get(0x1f_e000).is_none());
        assert_eq!(s.regions().len(), 1);
        assert_sound(s);
    });
}

#[test]
fn destroy_preserves_guard_region_when_f3_is_inactive() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();

        s.map_guarded_stack(0x20_0000, 4, 2, Backing::Demand)
            .unwrap();

        // Fault injection: F3 becomes inactive while its guard remains reserved.
        s.vm_mut().teardown().unwrap();

        assert!(matches!(
            s.destroy(),
            Err(E4Error::Vm(VmError::Inactive))
        ));

        // F4 must not discard metadata or report successful destruction.
        assert!(s.is_degraded());
        assert_eq!(
            s.lifecycle().state(),
            super::lifecycle::LifecycleState::Draining
        );
        assert_eq!(s.regions().len(), 2);
        assert!(s.regions().get(0x1f_e000).is_some());
        assert!(s.vm().guard_reserved(0x1f_e000));
    });
}

'@

$updated = $src.Replace($anchor, $insert + $anchor)

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$backup = "$path.before-guard-tests-$stamp.bak"
Copy-Item -LiteralPath $path -Destination $backup

$utf8 = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText($path, $updated, $utf8)

Write-Host "Guard regression tests inserted."
Write-Host "Backup: $backup"
Write-Host "Changed file: $path"

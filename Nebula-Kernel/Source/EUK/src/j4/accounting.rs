#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Accounting {
    pub controller_registrations: u64,
    pub source_registrations: u64,
    pub prepared: u64,
    pub committed: u64,
    pub aborted: u64,
    pub retired_routes: u64,
    pub failures: u64,
}
pub fn bump(v: &mut u64) -> core::result::Result<(), ()> {
    *v = v.checked_add(1).ok_or(())?;
    Ok(())
}

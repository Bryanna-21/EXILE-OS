//! Formats a [`Diagnosis`] into a fixed buffer without allocation or panics, so it is safe inside
//! an exception handler. The sink trait keeps the formatter host-testable; the kernel's
//! `traps::Report` is the production sink.
use super::cause::Cause;
use super::diagnosis::Diagnosis;
use super::region::Region;

pub trait Sink {
    fn str(&mut self, s: &str);
    /// Exactly `digits` (1..=16) lowercase hex digits.
    fn hex(&mut self, value: u64, digits: u32);
}

#[cfg(not(test))]
impl Sink for crate::traps::Report {
    fn str(&mut self, s: &str) {
        self.push_str(s)
    }
    fn hex(&mut self, value: u64, digits: u32) {
        self.push_hex(value, digits)
    }
}

pub const fn region_name(r: Region) -> &'static str {
    match r {
        Region::Null => "null-page",
        Region::User => "user-space",
        Region::NonCanonical => "non-canonical",
        Region::Text => "kernel-text",
        Region::Rodata => "kernel-rodata",
        Region::Data => "kernel-data",
        Region::BootGuard => "boot-stack-guard",
        Region::BootStack => "boot-stack",
        Region::StackGuard { .. } => "u3-stack-guard",
        Region::StackBody { .. } => "u3-stack",
        Region::StackWindowUnused => "u3-window-unused",
        Region::StackArea => "kernel-stack-area",
        Region::DirectMap => "direct-map",
        Region::KernelOther => "kernel-other",
    }
}

fn slot_of(d: &Diagnosis) -> Option<usize> {
    match d.cause {
        Cause::StackOverflow { slot, .. } | Cause::GuardPageAccess { slot, .. } => slot,
        _ => match d.address_region {
            Some(Region::StackGuard { slot }) | Some(Region::StackBody { slot }) => Some(slot),
            _ => None,
        },
    }
}

pub fn write_diagnosis<S: Sink>(d: &Diagnosis, out: &mut S) {
    out.str("EUK: U4 fault vec=");
    out.hex(u64::from(d.vector), 2);
    out.str(" err=");
    out.hex(d.error_code, 4);
    out.str(" cr2=");
    out.hex(d.cr2, 16);
    out.str(" rip=");
    out.hex(d.rip, 16);
    out.str(" rsp=");
    out.hex(d.rsp, 16);
    out.str(" cause=");
    out.str(d.cause.name());
    out.str(" region=");
    out.str(d.address_region.map_or("n/a", region_name));
    out.str(" rip-region=");
    out.str(region_name(d.rip_region));
    if let Some(slot) = slot_of(d) {
        out.str(" slot=");
        out.hex(slot as u64, 1);
    }
    out.str("\n");
}

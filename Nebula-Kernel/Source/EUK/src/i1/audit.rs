//! Read-only consistency audit with a bounded findings buffer.
use super::ownership::RamGuard;
use super::registry::ResourceRegistry;
use super::reservation::{conflicts, is_duplicate};
use super::types::ReservationState;

pub const MAX_FINDINGS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingKind {
    InvalidDescriptor,
    DuplicateRecord,
    ExclusiveOverlap,
    GenerationMismatch,
    OwnershipInconsistent,
    RamOverlap,
    PendingRelease,
    LiveCountMismatch,
    OwnerIndexMismatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finding {
    pub kind: FindingKind,
    pub slot: u16,
    pub other: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditReport {
    findings: [Option<Finding>; MAX_FINDINGS],
    stored: usize,
    /// Total findings seen, including any that did not fit.
    pub total: u32,
}

impl AuditReport {
    fn new() -> Self {
        Self {
            findings: [None; MAX_FINDINGS],
            stored: 0,
            total: 0,
        }
    }
    fn push(&mut self, kind: FindingKind, slot: usize, other: Option<usize>) {
        self.total = self.total.saturating_add(1);
        if self.stored < MAX_FINDINGS {
            self.findings[self.stored] = Some(Finding {
                kind,
                slot: slot as u16,
                other: other.map(|o| o as u16),
            });
            self.stored += 1;
        }
    }
    pub fn findings(&self) -> impl Iterator<Item = &Finding> {
        self.findings[..self.stored].iter().flatten()
    }
    pub fn is_clean(&self) -> bool {
        self.total == 0
    }
    pub fn has(&self, kind: FindingKind) -> bool {
        self.findings().any(|f| f.kind == kind)
    }
    /// True when the buffer overflowed and findings were dropped.
    pub fn truncated(&self) -> bool {
        self.total as usize > self.stored
    }
    /// Findings other than pending-release obligations (which are expected mid-recovery).
    pub fn has_corruption(&self) -> bool {
        self.findings()
            .any(|f| f.kind != FindingKind::PendingRelease)
            || self.truncated()
    }
}

pub fn audit<const N: usize, G: RamGuard>(
    registry: &ResourceRegistry<N>,
    guard: &G,
) -> AuditReport {
    let mut report = AuditReport::new();
    let mut occupied = 0u32;
    for i in 0..N {
        let Some((generation, Some(rec))) = registry.slot_view(i) else {
            continue;
        };
        occupied += 1;
        let d = rec.descriptor();
        if d.revalidate().is_err() {
            report.push(FindingKind::InvalidDescriptor, i, None);
        }
        if rec.id().slot() as usize != i || !generation.matches(rec.id().generation()) {
            report.push(FindingKind::GenerationMismatch, i, None);
        }
        if !d.owner().is_valid() {
            report.push(FindingKind::OwnershipInconsistent, i, None);
        }
        let r = d.range();
        if guard.overlaps_ram(r.space(), r.start(), r.end()) {
            report.push(FindingKind::RamOverlap, i, None);
        }
        if rec.state() == ReservationState::ReleasePending {
            report.push(FindingKind::PendingRelease, i, None);
        }
        for j in (i + 1)..N {
            let Some((_, Some(other))) = registry.slot_view(j) else {
                continue;
            };
            if conflicts(d, rec.sharing(), other.descriptor(), other.sharing()) {
                let kind = if is_duplicate(d, other.descriptor()) {
                    FindingKind::DuplicateRecord
                } else {
                    FindingKind::ExclusiveOverlap
                };
                report.push(kind, i, Some(j));
            }
        }
    }
    if occupied != u32::from(registry.live()) {
        report.push(FindingKind::LiveCountMismatch, 0, None);
    }
    // Recompute per-device counts from the records and compare with the owner index.
    let mut recomputed = 0u32;
    for i in 0..N {
        if let Some((_, Some(rec))) = registry.slot_view(i) {
            recomputed += 1;
            let owner = rec.descriptor().owner();
            let n = (0..N)
                .filter(|&k| {
                    registry
                        .slot_view(k)
                        .and_then(|(_, r)| r)
                        .is_some_and(|r| r.descriptor().owner() == owner)
                })
                .count() as u16;
            if registry.owners().count(owner) != n {
                report.push(FindingKind::OwnerIndexMismatch, i, None);
            }
        }
    }
    if registry.owners().total() != recomputed {
        report.push(FindingKind::OwnerIndexMismatch, 0, None);
    }
    report
}

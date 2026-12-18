use super::binding::Slot;
use super::irq_adapter::IrqOperations;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AuditReport {
    pub records: usize,
    pub vectors: usize,
    pub missing_owners: usize,
    pub orphaned_owners: usize,
    pub inconsistent: usize,
}
impl AuditReport {
    pub const fn is_clean(self) -> bool {
        self.inconsistent == 0
    }
}

/// Audit each J1 vector lease against the IRQ table, including both missing and untracked owners.
pub fn audit<const N: usize, T: IrqOperations + ?Sized>(slots: &[Slot; N], irq: &T) -> AuditReport {
    let mut report = AuditReport::default();
    let mut seen_vectors = [false; 256];
    for (slot_index, slot) in slots.iter().enumerate() {
        let Some(binding) = slot.record else { continue };
        report.records += 1;
        if binding.owner.binding.slot() as usize != slot_index
            || binding.owner.binding.generation() != slot.generation.current()
            || binding.owner.lease_registry_tag == 0
        {
            report.inconsistent += 1;
        }
        let full_mask = if binding.vectors.len() == 32 {
            u32::MAX
        } else {
            (1u32 << binding.vectors.len()) - 1
        };
        if binding.vectors.is_empty() || (binding.remaining & !full_mask) != 0 {
            report.inconsistent += 1;
        }
        if binding.state == super::lifecycle::BindingState::Bound && binding.remaining != full_mask
        {
            report.inconsistent += 1;
        }
        if binding.state == super::lifecycle::BindingState::Binding {
            report.inconsistent += 1;
        }
        if !binding.obligation_held {
            report.inconsistent += 1;
        }
        let mut generations = [0u32; 32];
        let mut generation_count = 0usize;
        for (index, lease) in binding.vectors.iter().enumerate() {
            let vector = lease.vector;
            let bit = 1u32 << index;
            let tracked = binding.remaining & bit != 0;
            let owner_matches = super::irq_adapter::owner_matches(irq, vector, binding.irq_owner);
            report.vectors += 1;
            if seen_vectors[vector as usize] {
                report.inconsistent += 1;
            }
            seen_vectors[vector as usize] = true;
            if lease.owner != binding.owner.holder.get()
                || lease.generation == 0
                || generations[..generation_count].contains(&lease.generation)
            {
                report.inconsistent += 1;
            }
            generations[generation_count] = lease.generation;
            generation_count += 1;
            if tracked && !owner_matches {
                report.missing_owners += 1;
                report.inconsistent += 1;
            }
            if !tracked && owner_matches {
                report.orphaned_owners += 1;
                report.inconsistent += 1;
            }
        }
    }
    report
}

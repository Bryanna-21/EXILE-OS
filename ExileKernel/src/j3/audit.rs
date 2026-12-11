use super::{registry::DeliveryCoordinator, types::DeliveryState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AuditReport {
    pub active_records: usize,
    pub queued_records: usize,
    pub queue_entries: usize,
    pub counted_in_flight: u32,
    pub violations: usize,
}
impl AuditReport {
    pub const fn is_clean(self) -> bool {
        self.violations == 0
    }
}

pub fn audit<const N: usize, const Q: usize>(
    coordinator: &DeliveryCoordinator<N, Q>,
) -> AuditReport {
    let mut report = AuditReport::default();
    for (index, slot) in coordinator.slots.iter().enumerate() {
        let Some(record) = slot.record else { continue };
        report.active_records += 1;
        if !slot.generation.matches(record.identity.id.generation())
            || record.identity.id.slot() as usize != index
            || !record.in_flight_counted
            || record.deadline <= record.admitted_at
            || (record.outcome.is_some() && !record.dispatch_started)
            || (record.state == DeliveryState::Admitted && record.dispatch_started)
            || (matches!(
                record.state,
                DeliveryState::AwaitingAcknowledgement | DeliveryState::Deferred
            ) && (!record.dispatch_started || record.outcome.is_none()))
            || (record.queue_slot.is_some()
                && (!record.dispatch_started || record.outcome.is_none()))
            || matches!(
                record.state,
                DeliveryState::Created
                    | DeliveryState::Validated
                    | DeliveryState::Dispatching
                    | DeliveryState::Completing
                    | DeliveryState::Completed
                    | DeliveryState::Cancelled
                    | DeliveryState::Failed
            )
        {
            report.violations += 1;
        }
        if record.in_flight_counted {
            report.counted_in_flight = report.counted_in_flight.saturating_add(1);
        }
        match record.queue_slot {
            Some(queue_index) => {
                report.queued_records += 1;
                let valid = coordinator
                    .queue
                    .get(queue_index as usize)
                    .and_then(|v| *v)
                    .map(|entry| {
                        entry.id == record.id()
                            && entry.owner == record.owner
                            && entry.deadline == record.deadline
                    })
                    .unwrap_or(false);
                if !valid
                    || !matches!(
                        record.state,
                        DeliveryState::Deferred | DeliveryState::RecoveryRequired
                    )
                {
                    report.violations += 1;
                }
            }
            None if record.state == DeliveryState::Deferred => report.violations += 1,
            None => {}
        }
        for other in coordinator.slots.iter().filter_map(|s| s.record) {
            if other.id() != record.id()
                && other.identity.binding_registry_tag == record.identity.binding_registry_tag
                && other.identity.binding == record.identity.binding
                && other.identity.vector == record.identity.vector
                && other.identity.sequence == record.identity.sequence
            {
                report.violations += 1;
            }
        }
    }
    for entry in coordinator.queue.iter().flatten() {
        report.queue_entries += 1;
        let slot = coordinator.slots.get(entry.id.slot() as usize);
        let valid = slot
            .and_then(|s| s.record)
            .map(|r| r.id() == entry.id && r.owner == entry.owner && r.queue_slot.is_some())
            .unwrap_or(false);
        if !valid {
            report.violations += 1;
        }
    }
    if report.counted_in_flight != coordinator.in_flight {
        report.violations += 1;
    }
    if report.queue_entries != report.queued_records {
        report.violations += 1;
    }
    report
}

use super::{
    delivery::DeliveryRecord,
    error::{J3Error, Result},
    generation::Generation,
    identity::DeliveryIdentity,
};

pub(super) fn find_slot<const N: usize>(slots: &[super::types::Slot; N]) -> Result<usize> {
    slots
        .iter()
        .position(|s| s.record.is_none() && !s.generation.retired())
        .ok_or(J3Error::Capacity)
}

pub(super) fn duplicate<const N: usize>(
    slots: &[super::types::Slot; N],
    identity: &DeliveryIdentity,
) -> bool {
    slots.iter().filter_map(|slot| slot.record).any(|record| {
        record.identity.binding_registry_tag == identity.binding_registry_tag
            && record.identity.binding == identity.binding
            && record.identity.vector == identity.vector
            && record.identity.sequence == identity.sequence
    })
}

pub(super) fn initial_record(
    identity: DeliveryIdentity,
    owner: super::identity::CompletionOwner,
    now: u64,
    deadline: u64,
) -> DeliveryRecord {
    DeliveryRecord {
        identity,
        owner,
        state: super::types::DeliveryState::Admitted,
        admitted_at: now,
        deadline,
        outcome: None,
        queue_slot: None,
        in_flight_counted: true,
        dispatch_started: false,
    }
}

pub(super) fn generation_for<const N: usize>(
    slots: &[super::types::Slot; N],
    index: usize,
) -> Result<Generation> {
    slots
        .get(index)
        .map(|slot| slot.generation)
        .ok_or(J3Error::Capacity)
}

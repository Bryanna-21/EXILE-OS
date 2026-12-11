use super::{
    error::{J3Error, Result},
    registry::DeliveryCoordinator,
    statistics::bump,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Terminal {
    Acknowledged,
    Completed,
    Cancelled,
}

pub(super) fn retire<const N: usize, const Q: usize>(
    coordinator: &mut DeliveryCoordinator<N, Q>,
    index: usize,
    terminal: Terminal,
) -> Result<()> {
    let record = coordinator
        .slots
        .get(index)
        .and_then(|s| s.record)
        .ok_or(J3Error::StaleHandle)?;
    if !record.in_flight_counted {
        return Err(J3Error::AccountingInvariant);
    }
    let next = super::inflight::release(coordinator.in_flight)?;
    coordinator.slots[index].record = None;
    coordinator.in_flight = next;
    if !coordinator.slots[index].generation.advance() {
        bump(&mut coordinator.stats.retired_slots);
    }
    match terminal {
        Terminal::Acknowledged => bump(&mut coordinator.stats.acknowledgements),
        Terminal::Completed => bump(&mut coordinator.stats.completions),
        Terminal::Cancelled => bump(&mut coordinator.stats.cancellations),
    }
    Ok(())
}

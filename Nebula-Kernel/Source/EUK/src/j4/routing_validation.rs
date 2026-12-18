use crate::j4::{
    controller::ControllerRecord,
    errors::{J4Error, Result},
    route::RouteRecord,
    routing_policy::RoutingPolicy,
    source::SourceRecord,
};
pub fn validate_pair(
    c: &ControllerRecord,
    s: &SourceRecord,
    p: &RoutingPolicy,
    d: crate::j4::destination::Destination,
) -> Result<()> {
    if s.descriptor.kind.is_reserved() {
        return Err(J4Error::ReservedSource);
    }
    p.permits(s.descriptor.kind, c.descriptor.kind)?;
    if let crate::j4::destination::Destination::Cpu(want) = s.descriptor.preferred {
        if d != crate::j4::destination::Destination::Cpu(want) {
            return Err(J4Error::DestinationRejected);
        }
    }
    c.descriptor
        .capabilities
        .supports(s.descriptor.trigger, s.descriptor.polarity, d)?;
    Ok(())
}
pub fn conflicts(
    existing: Option<RouteRecord>,
    source: crate::j4::identity::Key,
    controller: crate::j4::identity::Key,
    destination: crate::j4::destination::Destination,
) -> bool {
    existing.is_some_and(|r| {
        r.state != crate::j4::route::RouteState::RecoveryRequired
            && r.source == source
            && (r.controller != controller || r.destination != destination)
    })
}

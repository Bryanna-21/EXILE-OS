use super::{address::IpAddress, packet::PacketView, protocol::Protocol};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Inbound,
    Outbound,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Deny,
    Allow,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub direction: Direction,
    pub protocol: Option<Protocol>,
    pub source: Option<IpAddress>,
    pub destination: Option<IpAddress>,
    pub source_port: Option<u16>,
    pub destination_port: Option<u16>,
    pub interface: Option<u16>,
    pub action: Action,
}
impl Rule {
    pub fn matches(&self, d: Direction, p: PacketView, i: u16) -> bool {
        self.direction == d
            && self.protocol.map_or(true, |x| x == p.protocol)
            && self.source.map_or(true, |x| x == p.source)
            && self.destination.map_or(true, |x| x == p.destination)
            && self.source_port.map_or(true, |x| Some(x) == p.source_port)
            && self
                .destination_port
                .map_or(true, |x| Some(x) == p.destination_port)
            && self.interface.map_or(true, |x| x == i)
    }
}

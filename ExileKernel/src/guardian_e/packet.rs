use super::{
    address::IpAddress,
    error::{Error, Result},
    protocol::Protocol,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketView {
    pub source: IpAddress,
    pub destination: IpAddress,
    pub protocol: Protocol,
    pub source_port: Option<u16>,
    pub destination_port: Option<u16>,
    pub header_len: usize,
    pub packet_len: usize,
    pub ttl: u8,
}
pub fn parse_packet(b: &[u8]) -> Result<PacketView> {
    let v = *b.first().ok_or(Error::Truncated)? >> 4;
    match v {
        4 => super::ipv4::parse(b),
        6 => super::ipv6::parse(b),
        _ => Err(Error::InvalidVersion),
    }
}

use super::{
    address::IpAddress,
    error::{Error, Result},
    icmp,
    packet::PacketView,
    protocol::Protocol,
    tcp, udp,
};
pub fn parse(b: &[u8]) -> Result<PacketView> {
    if b.len() < 40 {
        return Err(Error::Truncated);
    }
    if b[0] >> 4 != 6 {
        return Err(Error::InvalidVersion);
    }
    let n = 40usize
        .checked_add(u16::from_be_bytes([b[4], b[5]]) as usize)
        .ok_or(Error::InvalidLength)?;
    if n > b.len() {
        return Err(Error::InvalidLength);
    }
    let p = Protocol::from(b[6]);
    if matches!(
        p,
        Protocol::Other(0) | Protocol::Other(43) | Protocol::Other(44)
    ) {
        return Err(Error::UnsupportedProtocol);
    }
    let mut s = [0; 16];
    let mut d = [0; 16];
    s.copy_from_slice(&b[8..24]);
    d.copy_from_slice(&b[24..40]);
    let (a, z) = match p {
        Protocol::Tcp => {
            let x = tcp::ports(&b[40..n])?;
            (Some(x.0), Some(x.1))
        }
        Protocol::Udp => {
            let x = udp::ports(&b[40..n])?;
            (Some(x.0), Some(x.1))
        }
        Protocol::IcmpV6 => {
            let _ = icmp::parse(&b[40..n])?;
            (None, None)
        }
        _ => (None, None),
    };
    Ok(PacketView {
        source: IpAddress::V6(s),
        destination: IpAddress::V6(d),
        protocol: p,
        source_port: a,
        destination_port: z,
        header_len: 40,
        packet_len: n,
        ttl: b[7],
    })
}

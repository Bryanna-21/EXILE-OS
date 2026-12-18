use super::{
    address::IpAddress,
    error::{Error, Result},
    icmp,
    packet::PacketView,
    protocol::Protocol,
    tcp, udp,
};
pub fn parse(b: &[u8]) -> Result<PacketView> {
    if b.len() < 20 {
        return Err(Error::Truncated);
    }
    if b[0] >> 4 != 4 {
        return Err(Error::InvalidVersion);
    }
    let h = ((b[0] & 15) as usize) * 4;
    if h < 20 || h > b.len() {
        return Err(Error::MalformedHeader);
    }
    let n = u16::from_be_bytes([b[2], b[3]]) as usize;
    if n < h || n > b.len() {
        return Err(Error::InvalidLength);
    }
    if b[6] & 0x3f != 0 || b[7] != 0 {
        return Err(Error::Fragmented);
    }
    let p = Protocol::from(b[9]);
    let (s, d) = match p {
        Protocol::Tcp => {
            let x = tcp::ports(&b[h..n])?;
            (Some(x.0), Some(x.1))
        }
        Protocol::Udp => {
            let x = udp::ports(&b[h..n])?;
            (Some(x.0), Some(x.1))
        }
        Protocol::Icmp => {
            let _ = icmp::parse(&b[h..n])?;
            (None, None)
        }
        _ => (None, None),
    };
    Ok(PacketView {
        source: IpAddress::V4([b[12], b[13], b[14], b[15]]),
        destination: IpAddress::V4([b[16], b[17], b[18], b[19]]),
        protocol: p,
        source_port: s,
        destination_port: d,
        header_len: h,
        packet_len: n,
        ttl: b[8],
    })
}

use super::error::{Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UdpHeader {
    pub source: u16,
    pub destination: u16,
    pub length: u16,
}
pub fn parse(b: &[u8]) -> Result<UdpHeader> {
    if b.len() < 8 {
        return Err(Error::Truncated);
    }
    let n = u16::from_be_bytes([b[4], b[5]]);
    if n < 8 || n as usize > b.len() {
        return Err(Error::InvalidLength);
    }
    Ok(UdpHeader {
        source: u16::from_be_bytes([b[0], b[1]]),
        destination: u16::from_be_bytes([b[2], b[3]]),
        length: n,
    })
}
pub fn ports(b: &[u8]) -> Result<(u16, u16)> {
    let h = parse(b)?;
    Ok((h.source, h.destination))
}

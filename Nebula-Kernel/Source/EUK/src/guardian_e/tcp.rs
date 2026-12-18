use super::error::{Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpHeader {
    pub source: u16,
    pub destination: u16,
    pub sequence: u32,
    pub flags: u8,
    pub header_len: usize,
}
pub fn parse(b: &[u8]) -> Result<TcpHeader> {
    if b.len() < 20 {
        return Err(Error::Truncated);
    }
    let n = ((b[12] >> 4) as usize) * 4;
    if n < 20 || n > b.len() {
        return Err(Error::MalformedHeader);
    }
    Ok(TcpHeader {
        source: u16::from_be_bytes([b[0], b[1]]),
        destination: u16::from_be_bytes([b[2], b[3]]),
        sequence: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
        flags: b[13],
        header_len: n,
    })
}
pub fn ports(b: &[u8]) -> Result<(u16, u16)> {
    let h = parse(b)?;
    Ok((h.source, h.destination))
}

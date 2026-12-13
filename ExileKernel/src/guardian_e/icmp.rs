use super::error::{Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IcmpHeader {
    pub kind: u8,
    pub code: u8,
}
pub fn parse(b: &[u8]) -> Result<IcmpHeader> {
    if b.len() < 4 {
        return Err(Error::Truncated);
    }
    Ok(IcmpHeader {
        kind: b[0],
        code: b[1],
    })
}

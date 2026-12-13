use super::error::{Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DnsHeader {
    pub id: u16,
    pub flags: u16,
    pub questions: u16,
    pub answers: u16,
}
pub fn parse(b: &[u8]) -> Result<DnsHeader> {
    if b.len() < 12 {
        return Err(Error::Truncated);
    }
    let q = u16::from_be_bytes([b[4], b[5]]);
    if q > 16 {
        return Err(Error::InvalidLength);
    }
    Ok(DnsHeader {
        id: u16::from_be_bytes([b[0], b[1]]),
        flags: u16::from_be_bytes([b[2], b[3]]),
        questions: q,
        answers: u16::from_be_bytes([b[6], b[7]]),
    })
}
pub fn name_end(b: &[u8], start: usize) -> Result<usize> {
    let mut i = start;
    let mut labels = 0;
    loop {
        let n = *b.get(i).ok_or(Error::Truncated)? as usize;
        if n & 0xc0 == 0xc0 {
            return if i.checked_add(1).map_or(false, |x| x < b.len()) {
                Ok(i + 2)
            } else {
                Err(Error::Truncated)
            };
        }
        if n & 0xc0 != 0 || n > 63 {
            return Err(Error::MalformedHeader);
        }
        i += 1;
        if n == 0 {
            return Ok(i);
        }
        labels += 1;
        if labels > 127 {
            return Err(Error::InvalidLength);
        }
        i = i.checked_add(n).ok_or(Error::InvalidLength)?;
        if i > b.len() {
            return Err(Error::Truncated);
        }
    }
}

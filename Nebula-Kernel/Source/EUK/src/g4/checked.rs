use crate::g4::error::Error;
pub fn read_u16(b:&[u8],o:usize)->Result<u16,Error>{let e=o.checked_add(2).ok_or(Error::Truncated)?;let s=b.get(o..e).ok_or(Error::Truncated)?;Ok(u16::from_le_bytes([s[0],s[1]]))}
pub fn read_u32(b:&[u8],o:usize)->Result<u32,Error>{let e=o.checked_add(4).ok_or(Error::Truncated)?;let s=b.get(o..e).ok_or(Error::Truncated)?;Ok(u32::from_le_bytes([s[0],s[1],s[2],s[3]]))}
pub fn read_u64(b:&[u8],o:usize)->Result<u64,Error>{let e=o.checked_add(8).ok_or(Error::Truncated)?;let s=b.get(o..e).ok_or(Error::Truncated)?;let mut a=[0;8];a.copy_from_slice(s);Ok(u64::from_le_bytes(a))}
pub fn to_usize(v:u64)->Result<usize,Error>{usize::try_from(v).map_err(|_|Error::FileRange)}
pub fn end(s:u64,n:u64)->Result<u64,Error>{s.checked_add(n).ok_or(Error::AddressOverflow)}
pub fn align_up(v:u64,a:u64)->Result<u64,Error>{if a==0||!a.is_power_of_two(){return Err(Error::BadAlignment)}v.checked_add(a-1).map(|x|x&!(a-1)).ok_or(Error::AddressOverflow)}

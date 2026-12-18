use crate::g4::error::Error;
pub const SIZE:usize=16;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct ElfIdent{pub os_abi:u8,pub abi_version:u8}
impl ElfIdent{
 pub fn parse(b:&[u8])->Result<Self,Error>{
  let i=b.get(..SIZE).ok_or(Error::Truncated)?;
  if i[..4]!=[0x7f,b'E',b'L',b'F']{return Err(Error::BadMagic)}
  if i[4]!=2{return Err(Error::UnsupportedClass)}
  if i[5]!=1{return Err(Error::UnsupportedEndian)}
  if i[6]!=1{return Err(Error::UnsupportedIdentVersion)}
  if i[7]!=0||i[8]!=0{return Err(Error::UnsupportedAbi)}
  Ok(Self{os_abi:i[7],abi_version:i[8]})
 }
}

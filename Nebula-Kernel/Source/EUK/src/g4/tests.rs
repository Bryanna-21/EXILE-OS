#[cfg(test)]
mod tests{
 use crate::g4::{error::Error,load_plan,parser};
 fn fixture()->std::vec::Vec<u8>{
  let mut b=std::vec![0u8;0x1100];b[0..4].copy_from_slice(&[0x7f,b'E',b'L',b'F']);b[4]=2;b[5]=1;b[6]=1;
  b[16..18].copy_from_slice(&2u16.to_le_bytes());b[18..20].copy_from_slice(&62u16.to_le_bytes());b[20..24].copy_from_slice(&1u32.to_le_bytes());
  b[24..32].copy_from_slice(&0x40_0000u64.to_le_bytes());b[32..40].copy_from_slice(&64u64.to_le_bytes());b[52..54].copy_from_slice(&64u16.to_le_bytes());b[54..56].copy_from_slice(&56u16.to_le_bytes());b[56..58].copy_from_slice(&1u16.to_le_bytes());
  let p=64;b[p..p+4].copy_from_slice(&1u32.to_le_bytes());b[p+4..p+8].copy_from_slice(&5u32.to_le_bytes());b[p+8..p+16].copy_from_slice(&0x1000u64.to_le_bytes());b[p+16..p+24].copy_from_slice(&0x40_0000u64.to_le_bytes());b[p+32..p+40].copy_from_slice(&0x100u64.to_le_bytes());b[p+40..p+48].copy_from_slice(&0x1000u64.to_le_bytes());b[p+48..p+56].copy_from_slice(&0x1000u64.to_le_bytes());b[0x1000]=0x90;b
 }
 #[test]fn parses_valid_static_elf64(){let b=fixture();let p=parser::parse(&b).unwrap();assert_eq!(p.header.entry,0x40_0000);let plan=load_plan::build(&b).unwrap();assert_eq!(plan.count,1);assert_eq!(plan.mapped_pages,17);}
 #[test]fn rejects_truncation_and_magic(){assert_eq!(parser::parse(&[0;63]).unwrap_err(),Error::Truncated);let mut b=fixture();b[0]=0;assert_eq!(parser::parse(&b).unwrap_err(),Error::BadMagic);}
 #[test]fn rejects_phdr_table_overflow(){let mut b=fixture();b[32..40].copy_from_slice(&u64::MAX.to_le_bytes());assert_eq!(parser::parse(&b).unwrap_err(),Error::ProgramHeaderTableOutOfBounds);}
 #[test]fn rejects_file_overrun(){let mut b=fixture();b[72..80].copy_from_slice(&0x10_0000u64.to_le_bytes());assert_eq!(load_plan::build(&b).unwrap_err(),Error::FileRange);}
 #[test]fn accepts_execute_only_elf_segment_flags(){let mut b=fixture();b[68..72].copy_from_slice(&1u32.to_le_bytes());let p=load_plan::build(&b).unwrap();assert!(p.segments[0].unwrap().perms.exec);assert!(p.segments[0].unwrap().perms.read);}
 #[test]
fn accepts_write_only_elf_segment_flags() {
    let mut b = fixture();
    b.resize(0x1200, 0);
    b[56..58].copy_from_slice(&2u16.to_le_bytes());

    // Preserve the executable segment containing the ELF entry point.
    // Add a separate writable, non-executable PT_LOAD segment.
    let p = 120usize;
    b[p..p + 4].copy_from_slice(&1u32.to_le_bytes());
    b[p + 4..p + 8].copy_from_slice(&2u32.to_le_bytes());
    b[p + 8..p + 16].copy_from_slice(&0x1100u64.to_le_bytes());
    b[p + 16..p + 24].copy_from_slice(&0x50_0100u64.to_le_bytes());
    b[p + 32..p + 40].copy_from_slice(&0x100u64.to_le_bytes());
    b[p + 40..p + 48].copy_from_slice(&0x1000u64.to_le_bytes());
    b[p + 48..p + 56].copy_from_slice(&0x1000u64.to_le_bytes());

    let plan = load_plan::build(&b).unwrap();

    let executable = plan.segments[0].unwrap();
    let writable = plan.segments[1].unwrap();

    assert!(executable.perms.exec);
    assert!(writable.perms.write);
    assert!(!writable.perms.exec);
    assert!(writable.perms.read);
}
 #[test]fn rejects_wx(){let mut b=fixture();b[68..72].copy_from_slice(&7u32.to_le_bytes());assert_eq!(load_plan::build(&b).unwrap_err(),Error::WritableExecutable);}
 #[test]fn rejects_nonexec_entry(){let mut b=fixture();b[24..32].copy_from_slice(&0x50_0000u64.to_le_bytes());assert_eq!(load_plan::build(&b).unwrap_err(),Error::InvalidEntry);}
 #[test]fn rejects_bad_alignment(){let mut b=fixture();b[112..120].copy_from_slice(&3u64.to_le_bytes());assert_eq!(load_plan::build(&b).unwrap_err(),Error::BadAlignment);}
 #[test]fn rejects_unknown_segment_type(){let mut b=fixture();b[64..68].copy_from_slice(&0x7000_0000u32.to_le_bytes());assert_eq!(load_plan::build(&b).unwrap_err(),Error::UnsupportedProgramHeader);}
}

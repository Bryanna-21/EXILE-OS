//! Bounded ATA PIO (primary-channel, master, LBA28) block read path.
//! Early-boot polling driver for QEMU's IDE compatibility device; no DMA or SMP support.
use core::arch::asm;

const DATA:u16=0x1F0; const ERROR:u16=0x1F1; const COUNT:u16=0x1F2;
const LBA0:u16=0x1F3; const LBA1:u16=0x1F4; const LBA2:u16=0x1F5;
const DRIVE:u16=0x1F6; const STATUS:u16=0x1F7; const COMMAND:u16=0x1F7;
const ALT_STATUS:u16=0x3F6; const BSY:u8=0x80; const DRQ:u8=0x08;
const ERR:u8=0x01; const DF:u8=0x20; const POLL_LIMIT:usize=1_000_000;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Error { InvalidLba, NoDevice, Timeout, DeviceFault(u8), DeviceError(u8), InvalidMbr, NoFat32Partition, InvalidFat32BootSector, InvalidPath, NotFound, BufferTooSmall, NoSpace, Unsupported }

#[derive(Clone, Copy)]
struct Partition { first_lba: u32, sectors: u32 }

fn le32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]])
}

/// Select a bounded primary FAT32 partition from an MBR. Only LBA28-addressable
/// partitions are accepted by this early-boot ATA driver.
fn find_fat32_partition(mbr: &[u8; 512]) -> Result<Partition, Error> {
    if mbr[510] != 0x55 || mbr[511] != 0xAA { return Err(Error::InvalidMbr); }
    for index in 0..4 {
        let entry = 446 + index * 16;
        let kind = mbr[entry + 4];
        if kind != 0x0B && kind != 0x0C { continue; }
        let first_lba = le32(mbr, entry + 8);
        let sectors = le32(mbr, entry + 12);
        let end = first_lba.checked_add(sectors).ok_or(Error::InvalidMbr)?;
        if first_lba == 0 || sectors == 0 || end > 0x1000_0000 {
            return Err(Error::InvalidMbr);
        }
        return Ok(Partition { first_lba, sectors });
    }
    Err(Error::NoFat32Partition)
}

/// Validate the FAT32 BPB sufficiently to safely hand its geometry to a filesystem layer.
fn validate_fat32_boot_sector(sector: &[u8; 512], partition: Partition) -> Result<(), Error> {
    if sector[510] != 0x55 || sector[511] != 0xAA
        || u16::from_le_bytes([sector[11], sector[12]]) != 512
        || sector[13] == 0 || !sector[13].is_power_of_two()
        || u16::from_le_bytes([sector[14], sector[15]]) == 0
        || (sector[16] != 1 && sector[16] != 2)
        || le32(sector, 32) == 0 || le32(sector, 32) > partition.sectors
        || le32(sector, 36) == 0 || le32(sector, 44) < 2
        || &sector[82..90] != b"FAT32   " {
        return Err(Error::InvalidFat32BootSector);
    }
    Ok(())
}

fn outb(port:u16,value:u8) {
    // SAFETY: caller executes this early-boot driver at CPL0.
    unsafe { asm!("out dx, al",in("dx")port,in("al")value,options(nomem,nostack,preserves_flags)); }
}
fn inb(port:u16)->u8 {
    let value:u8;
    // SAFETY: caller executes this early-boot driver at CPL0.
    unsafe { asm!("in al, dx",in("dx")port,out("al")value,options(nomem,nostack,preserves_flags)); }
    value
}
fn outw(port:u16,value:u16) {
    // SAFETY: caller executes this early-boot driver at CPL0.
    unsafe { asm!("out dx, ax",in("dx")port,in("ax")value,options(nomem,nostack,preserves_flags)); }
}
fn inw(port:u16)->u16 {
    let value:u16;
    // SAFETY: caller executes this early-boot driver at CPL0.
    unsafe { asm!("in ax, dx",in("dx")port,out("ax")value,options(nomem,nostack,preserves_flags)); }
    value
}
fn delay_400ns() {
    let _=inb(ALT_STATUS); let _=inb(ALT_STATUS);
    let _=inb(ALT_STATUS); let _=inb(ALT_STATUS);
}
fn wait_ready(require_drq:bool)->Result<u8,Error> {
    for _ in 0..POLL_LIMIT {
        let status=inb(STATUS);
        if status==0 || status==0xFF { return Err(Error::NoDevice); }
        if status & BSY==0 {
            if status & ERR!=0 { return Err(Error::DeviceError(inb(ERROR))); }
            if status & DF!=0 { return Err(Error::DeviceFault(status)); }
            if !require_drq || status & DRQ!=0 { return Ok(status); }
        }
        core::hint::spin_loop();
    }
    Err(Error::Timeout)
}

/// Read one 512-byte sector from the primary-master ATA device using LBA28.
pub fn read_sector(lba:u32,out:&mut [u8;512])->Result<(),Error> {
    if lba>0x0FFF_FFFF { return Err(Error::InvalidLba); }
    // Select the target device before polling its status register. On an idle
    // QEMU IDE channel the status register reads 0 until a device is selected;
    // polling first incorrectly reports a present disk as absent.
    outb(DRIVE,0xE0|((lba>>24) as u8 & 0x0F));
    delay_400ns();
    let _=wait_ready(false)?;
    outb(COUNT,1); outb(LBA0,lba as u8);
    outb(LBA1,(lba>>8) as u8); outb(LBA2,(lba>>16) as u8);
    outb(COMMAND,0x20);
    let _=wait_ready(true)?;
    for word in 0..256 {
        let bytes=inw(DATA).to_le_bytes();
        out[word*2]=bytes[0]; out[word*2+1]=bytes[1];
    }
    let _=wait_ready(false)?;
    Ok(())
}



fn wait_complete()->Result<u8,Error> {
    for _ in 0..POLL_LIMIT {
        let status=inb(STATUS);
        if status==0 || status==0xFF { return Err(Error::NoDevice); }
        if status & BSY==0 && status & DRQ==0 {
            if status & ERR!=0 { return Err(Error::DeviceError(inb(ERROR))); }
            if status & DF!=0 { return Err(Error::DeviceFault(status)); }
            return Ok(status);
        }
        core::hint::spin_loop();
    }
    Err(Error::Timeout)
}

/// Write one 512-byte sector using ATA PIO LBA28 and flush the device cache.
pub fn write_sector(lba:u32,input:&[u8;512])->Result<(),Error> {
    if lba>0x0FFF_FFFF { return Err(Error::InvalidLba); }
    outb(DRIVE,0xE0|((lba>>24) as u8 & 0x0F));
    delay_400ns();
    let _=wait_complete()?;
    outb(COUNT,1); outb(LBA0,lba as u8);
    outb(LBA1,(lba>>8) as u8); outb(LBA2,(lba>>16) as u8);
    outb(COMMAND,0x30);
    let _=wait_ready(true)?;
    for word in 0..256 {
        outw(DATA,u16::from_le_bytes([input[word*2],input[word*2+1]]));
    }
    let _=wait_complete()?;
    outb(COMMAND,0xE7);
    delay_400ns();
    let _=wait_complete()?;
    Ok(())
}

fn fat32_lfn_checksum(alias: &[u8]) -> u8 {
    alias.iter().fold(0u8, |sum, byte| sum.rotate_right(1).wrapping_add(*byte))
}

fn fat32_lfn_matches(units: &[u16; 260], wanted: &[u8]) -> bool {
    let mut encoded = [0u8; 780];
    let mut length = 0usize;
    let mut index = 0usize;
    while index < units.len() {
        let first = units[index];
        if first == 0 || first == 0xFFFF { break; }
        let code = if (0xD800..=0xDBFF).contains(&first) {
            if index + 1 >= units.len() { return false; }
            let second = units[index + 1];
            if !(0xDC00..=0xDFFF).contains(&second) { return false; }
            index += 1;
            0x10000 + (((first as u32 - 0xD800) << 10) | (second as u32 - 0xDC00))
        } else if (0xDC00..=0xDFFF).contains(&first) { return false; } else { first as u32 };
        let mut bytes = [0u8; 4];
        let count = if code < 0x80 { bytes[0] = code as u8; 1 }
        else if code < 0x800 { bytes[0]=(0xC0|(code>>6)) as u8; bytes[1]=(0x80|(code&0x3F)) as u8; 2 }
        else if code < 0x10000 { bytes[0]=(0xE0|(code>>12)) as u8; bytes[1]=(0x80|((code>>6)&0x3F)) as u8; bytes[2]=(0x80|(code&0x3F)) as u8; 3 }
        else { bytes[0]=(0xF0|(code>>18)) as u8; bytes[1]=(0x80|((code>>12)&0x3F)) as u8; bytes[2]=(0x80|((code>>6)&0x3F)) as u8; bytes[3]=(0x80|(code&0x3F)) as u8; 4 };
        if length + count > encoded.len() { return false; }
        encoded[length..length+count].copy_from_slice(&bytes[..count]);
        length += count;
        index += 1;
    }
    length == wanted.len() && encoded[..length].iter().zip(wanted).all(|(a,b)| {
        if a.is_ascii() && b.is_ascii() { a.eq_ignore_ascii_case(b) } else { a == b }
    })
}

fn fat32_find_entry(partition_lba: u32, sectors_per_cluster: u32, fat_start: u32, fat_sectors: u32, data_start: u32, total_sectors: u32, cluster: u32, wanted: &[u8], want_directory: bool) -> Option<(u32, u32)> {
    const OFFSETS: [usize; 13] = [1,3,5,7,9,14,16,18,20,22,24,28,30];
    let mut current = cluster;
    for _ in 0..128 {
        if current < 2 { return None; }
        let first_sector = data_start.checked_add((current - 2).checked_mul(sectors_per_cluster)?)?;
        if first_sector.checked_add(sectors_per_cluster)? > total_sectors { return None; }
        let mut lfn = [0xFFFFu16; 260];
        let mut expected = 0u8;
        let mut checksum = 0u8;
        for sector_index in 0..sectors_per_cluster {
            let mut sector = [0u8; 512];
            read_sector(partition_lba.checked_add(first_sector)?.checked_add(sector_index)?, &mut sector).ok()?;
            for entry in sector.chunks_exact(32) {
                if entry[0] == 0 { return None; }
                if entry[0] == 0xE5 { expected = 0; continue; }
                if entry[11] == 0x0F {
                    let ordinal = entry[0] & 0x1F;
                    if entry[0] & 0x40 != 0 { expected = ordinal; checksum = entry[13]; lfn.fill(0xFFFF); }
                    if ordinal == 0 || ordinal > 20 || ordinal != expected || entry[13] != checksum
                        || entry[12] != 0 || u16::from_le_bytes([entry[26],entry[27]]) != 0 {
                        expected = 0; continue;
                    }
                    let base = (ordinal as usize - 1) * 13;
                    for (i, offset) in OFFSETS.iter().enumerate() {
                        lfn[base+i] = u16::from_le_bytes([entry[*offset],entry[*offset+1]]);
                    }
                    expected -= 1;
                    continue;
                }
                let is_directory = entry[11] & 0x10 != 0;
                let mut short = [0u8; 12];
                let mut n = 0usize;
                for byte in &entry[..8] { if *byte != b' ' { short[n]=byte.to_ascii_uppercase(); n+=1; } }
                if entry[8..11].iter().any(|b| *b != b' ') {
                    short[n]=b'.'; n+=1;
                    for byte in &entry[8..11] { if *byte != b' ' { short[n]=byte.to_ascii_uppercase(); n+=1; } }
                }
                let short_match = n == wanted.len() && short[..n].iter().zip(wanted).all(|(a,b)| a.eq_ignore_ascii_case(b));
                let long_match = expected == 0 && fat32_lfn_checksum(&entry[..11]) == checksum
                    && fat32_lfn_matches(&lfn, wanted);
                expected = 0;
                if (short_match || long_match) && is_directory == want_directory {
                    let high = u16::from_le_bytes([entry[20],entry[21]]) as u32;
                    let low = u16::from_le_bytes([entry[26],entry[27]]) as u32;
                    let size = u32::from_le_bytes([entry[28],entry[29],entry[30],entry[31]]);
                    return Some(((high << 16) | low, size));
                }
            }
        }
        let fat_byte = current.checked_mul(4)?;
        let fat_sector_index = fat_byte / 512;
        if fat_sector_index >= fat_sectors { return None; }
        let mut sector = [0u8; 512];
        read_sector(partition_lba.checked_add(fat_start)?.checked_add(fat_sector_index)?, &mut sector).ok()?;
        let offset = (fat_byte % 512) as usize;
        let next = u32::from_le_bytes([sector[offset],sector[offset+1],sector[offset+2],sector[offset+3]]) & 0x0FFF_FFFF;
        if next >= 0x0FFF_FFF8 || next < 2 { return None; }
        current = next;
    }
    None
}

/// Validate the actual FAT32 root volume before publishing it through the kernel VFS.
pub fn mount_rootfs() -> Result<(), Error> {
    let mut mbr = [0u8; 512];
    read_sector(0, &mut mbr)?;
    let partition = find_fat32_partition(&mbr)?;
    let mut bpb = [0u8; 512];
    read_sector(partition.first_lba, &mut bpb)?;
    validate_fat32_boot_sector(&bpb, partition)?;
    let sectors_per_cluster = bpb[13] as u32;
    let reserved = u16::from_le_bytes([bpb[14], bpb[15]]) as u32;
    let fats = bpb[16] as u32;
    let fat_sectors = le32(&bpb, 36);
    let total_sectors = le32(&bpb, 32);
    let root_cluster = le32(&bpb, 44);
    let data_start = fats.checked_mul(fat_sectors)
        .and_then(|n| reserved.checked_add(n))
        .ok_or(Error::InvalidFat32BootSector)?;
    if sectors_per_cluster == 0 || fats == 0 || data_start >= total_sectors {
        return Err(Error::InvalidFat32BootSector);
    }
    let cluster_count = (total_sectors - data_start) / sectors_per_cluster;
    if root_cluster < 2 || root_cluster - 2 >= cluster_count {
        return Err(Error::InvalidFat32BootSector);
    }
    let fat_byte = root_cluster.checked_mul(4).ok_or(Error::InvalidFat32BootSector)?;
    let fat_sector = fat_byte / 512;
    if fat_sector >= fat_sectors {
        return Err(Error::InvalidFat32BootSector);
    }
    let fat_lba = partition.first_lba.checked_add(reserved)
        .and_then(|n| n.checked_add(fat_sector))
        .ok_or(Error::InvalidFat32BootSector)?;
    let mut fat = [0u8; 512];
    read_sector(fat_lba, &mut fat)?;
    let offset = (fat_byte % 512) as usize;
    let next = u32::from_le_bytes([
        fat[offset], fat[offset + 1], fat[offset + 2], fat[offset + 3],
    ]) & 0x0FFF_FFFF;
    if next == 0 || next == 1
        || (0x0FFF_FFF0..0x0FFF_FFF8).contains(&next)
        || (next < 0x0FFF_FFF8 && (next < 2 || next - 2 >= cluster_count)) {
        return Err(Error::InvalidFat32BootSector);
    }
    Ok(())
}

/// Read a file from the Nebula FAT32 rootfs using bounded, validated 8.3 and VFAT paths.
///
/// This is the FAT32 backend path resolver. The kernel root VFS mount validates the volume
/// before exposing these operations to native user processes. Each component is resolved
/// relative to the preceding directory cluster.
pub fn read_rootfs_file(path: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    const MAX_PATH: usize = 128;
    if path.is_empty() || path.len() > MAX_PATH || output.is_empty() {
        return Err(Error::InvalidPath);
    }
    let path = path.strip_prefix(b"/").unwrap_or(path);
    if path.is_empty() || path.ends_with(b"/") || path.contains(&0) {
        return Err(Error::InvalidPath);
    }

    let mut mbr = [0u8; 512];
    read_sector(0, &mut mbr)?;
    let partition = find_fat32_partition(&mbr)?;
    let mut bpb = [0u8; 512];
    read_sector(partition.first_lba, &mut bpb)?;
    validate_fat32_boot_sector(&bpb, partition)?;
    let spc = bpb[13] as u32;
    let reserved = u16::from_le_bytes([bpb[14], bpb[15]]) as u32;
    let fats = bpb[16] as u32;
    let fat_size = le32(&bpb, 36);
    let root_cluster = le32(&bpb, 44);
    let total_sectors = le32(&bpb, 32);
    let fat_start = reserved;
    let data_start = fats.checked_mul(fat_size)
        .and_then(|n| reserved.checked_add(n))
        .ok_or(Error::InvalidFat32BootSector)?;
    if spc == 0 || data_start >= total_sectors {
        return Err(Error::InvalidFat32BootSector);
    }

    let mut directory = root_cluster;
    let mut components = path.split(|b| *b == b'/').peekable();
    let mut file_cluster = 0u32;
    let mut file_size = 0u32;
    while let Some(component) = components.next() {
        if component.is_empty() || component == b"." || component == b".." {
            return Err(Error::InvalidPath);
        }
        if component.is_empty() || component.len() > 255
            || component.iter().any(|byte| *byte < 0x20
                || b"\"*/:<>?\\\\|".contains(byte))
            || component.ends_with(b" ") || component.ends_with(b".") {
            return Err(Error::InvalidPath);
        }

        let final_component = components.peek().is_none();
        let (cluster, size) = fat32_find_entry(
            partition.first_lba, spc, fat_start, fat_size, data_start,
            total_sectors, directory, component, !final_component,
        ).ok_or(Error::NotFound)?;
        if final_component {
            file_cluster = cluster;
            file_size = size;
        } else {
            directory = cluster;
        }
    }

    let length = file_size as usize;
    if length > output.len() {
        return Err(Error::BufferTooSmall);
    }
    let mut cluster = file_cluster;
    let mut copied = 0usize;
    for _ in 0..128 {
        if copied >= length {
            return Ok(copied);
        }
        if cluster < 2 {
            return Err(Error::InvalidFat32BootSector);
        }
        let first_sector = data_start
            .checked_add((cluster - 2).checked_mul(spc).ok_or(Error::InvalidFat32BootSector)?)
            .ok_or(Error::InvalidFat32BootSector)?;
        if first_sector.checked_add(spc).is_none_or(|end| end > total_sectors) {
            return Err(Error::InvalidFat32BootSector);
        }
        for sector_index in 0..spc {
            if copied >= length { break; }
            let lba = partition.first_lba
                .checked_add(first_sector)
                .and_then(|n| n.checked_add(sector_index))
                .ok_or(Error::InvalidFat32BootSector)?;
            let mut sector = [0u8; 512];
            read_sector(lba, &mut sector)?;
            let count = core::cmp::min(512, length - copied);
            output[copied..copied + count].copy_from_slice(&sector[..count]);
            copied += count;
        }
        if copied >= length {
            return Ok(copied);
        }
        let fat_byte = cluster.checked_mul(4).ok_or(Error::InvalidFat32BootSector)?;
        let fat_sector_index = fat_byte / 512;
        if fat_sector_index >= fat_size {
            return Err(Error::InvalidFat32BootSector);
        }
        let mut fat_sector = [0u8; 512];
        read_sector(
            partition.first_lba.checked_add(fat_start)
                .and_then(|n| n.checked_add(fat_sector_index))
                .ok_or(Error::InvalidFat32BootSector)?,
            &mut fat_sector,
        )?;
        let offset = (fat_byte % 512) as usize;
        cluster = u32::from_le_bytes([
            fat_sector[offset], fat_sector[offset + 1],
            fat_sector[offset + 2], fat_sector[offset + 3],
        ]) & 0x0FFF_FFFF;
        if cluster >= 0x0FFF_FFF8 || cluster < 2 {
            return Err(Error::InvalidFat32BootSector);
        }
    }
    Err(Error::InvalidFat32BootSector)
}

fn fat32_emit_utf8(code: u32, output: &mut [u8], length: &mut usize) -> Result<(), Error> {
    let mut bytes = [0u8; 4];
    let count = if code < 0x80 { bytes[0]=code as u8; 1 }
    else if code < 0x800 { bytes[0]=(0xC0|(code>>6)) as u8; bytes[1]=(0x80|(code&0x3F)) as u8; 2 }
    else if code < 0x10000 { bytes[0]=(0xE0|(code>>12)) as u8; bytes[1]=(0x80|((code>>6)&0x3F)) as u8; bytes[2]=(0x80|(code&0x3F)) as u8; 3 }
    else { bytes[0]=(0xF0|(code>>18)) as u8; bytes[1]=(0x80|((code>>12)&0x3F)) as u8; bytes[2]=(0x80|((code>>6)&0x3F)) as u8; bytes[3]=(0x80|(code&0x3F)) as u8; 4 };
    if *length + count > output.len() { return Err(Error::BufferTooSmall); }
    output[*length..*length+count].copy_from_slice(&bytes[..count]);
    *length += count;
    Ok(())
}

fn fat32_emit_lfn(units: &[u16; 260], output: &mut [u8], length: &mut usize) -> Result<bool, Error> {
    let mut index = 0usize;
    let start = *length;
    while index < units.len() {
        let first = units[index];
        if first == 0 || first == 0xFFFF { break; }
        let code = if (0xD800..=0xDBFF).contains(&first) {
            if index+1 >= units.len() || !(0xDC00..=0xDFFF).contains(&units[index+1]) { return Ok(false); }
            index += 1;
            0x10000 + (((first as u32-0xD800)<<10)|(units[index] as u32-0xDC00))
        } else if (0xDC00..=0xDFFF).contains(&first) { return Ok(false); } else { first as u32 };
        fat32_emit_utf8(code, output, length)?;
        index += 1;
    }
    Ok(*length > start)
}

fn fat32_next_cluster(partition_lba: u32, fat_start: u32, fat_sectors: u32, cluster: u32) -> Result<Option<u32>, Error> {
    let byte = cluster.checked_mul(4).ok_or(Error::InvalidFat32BootSector)?;
    let sector_index = byte / 512;
    if sector_index >= fat_sectors { return Err(Error::InvalidFat32BootSector); }
    let mut sector = [0u8; 512];
    read_sector(partition_lba.checked_add(fat_start).and_then(|n|n.checked_add(sector_index)).ok_or(Error::InvalidFat32BootSector)?, &mut sector)?;
    let offset = (byte % 512) as usize;
    let next = u32::from_le_bytes([sector[offset],sector[offset+1],sector[offset+2],sector[offset+3]]) & 0x0FFF_FFFF;
    if next >= 0x0FFF_FFF8 { Ok(None) }
    else if next < 2 { Err(Error::InvalidFat32BootSector) }
    else { Ok(Some(next)) }
}


/// Locate an existing regular file by its exact FAT 8.3 alias.
fn fat32_find_short_location(
    partition_lba:u32, spc:u32, fat_start:u32, fat_sectors:u32,
    data_start:u32, total:u32, directory:u32, wanted:&[u8;11],
)->Result<(u32,u32,u32,usize),Error> {
    let mut cluster=directory;
    for _ in 0..128 {
        if cluster<2 { return Err(Error::InvalidFat32BootSector); }
        let first=data_start.checked_add((cluster-2).checked_mul(spc).ok_or(Error::InvalidFat32BootSector)?)
            .ok_or(Error::InvalidFat32BootSector)?;
        if first.checked_add(spc).is_none_or(|end|end>total) { return Err(Error::InvalidFat32BootSector); }
        for sector_index in 0..spc {
            let lba=partition_lba.checked_add(first).and_then(|n|n.checked_add(sector_index))
                .ok_or(Error::InvalidFat32BootSector)?;
            let mut sector=[0u8;512];
            read_sector(lba,&mut sector)?;
            for (index,entry) in sector.chunks_exact(32).enumerate() {
                if entry[0]==0 { return Err(Error::NotFound); }
                if entry[0]==0xE5 || entry[11]==0x0F || entry[11]&0x08!=0 || entry[11]&0x10!=0 { continue; }
                if &entry[..11]==wanted {
                    let high=u16::from_le_bytes([entry[20],entry[21]]) as u32;
                    let low=u16::from_le_bytes([entry[26],entry[27]]) as u32;
                    let size=le32(entry,28);
                    return Ok(((high<<16)|low,size,lba,index*32));
                }
            }
        }
        match fat32_next_cluster(partition_lba,fat_start,fat_sectors,cluster)? {
            Some(next)=>cluster=next,
            None=>return Err(Error::NotFound),
        }
    }
    Err(Error::InvalidFat32BootSector)
}

fn fat32_short_name(component:&[u8])->Result<[u8;11],Error> {
    let mut result=[b' ';11];
    let mut dot=None;
    for (i,byte) in component.iter().enumerate() {
        if *byte==b'.' {
            if dot.is_some() { return Err(Error::InvalidPath); }
            dot=Some(i);
        }
    }
    let split=dot.unwrap_or(component.len());
    let base=&component[..split];
    let ext=if let Some(index)=dot { &component[index+1..] } else { &[] };
    if base.is_empty() || base.len()>8 || ext.len()>3 || (dot.is_some() && ext.is_empty()) {
        return Err(Error::InvalidPath);
    }
    for (i,byte) in base.iter().enumerate().chain(ext.iter().enumerate().map(|(i,b)|(i+8,b))) {
        if !byte.is_ascii_alphanumeric() && !b"$%'-_@~`!(){}^#&".contains(byte) {
            return Err(Error::InvalidPath);
        }
        result[i]=byte.to_ascii_uppercase();
    }
    Ok(result)
}

/// Update an existing 8.3 file with at most one 512-byte sector of data.
/// The first writable milestone deliberately does not create names or extend multi-cluster files.
pub fn write_rootfs_file(path: &[u8], data: &[u8]) -> Result<usize, Error> {
    const MAX_PATH: usize = 128;
    const MAX_WRITE: usize = 4096;
    const MAX_FILE_CLUSTERS: usize = 128;
    if path.is_empty() || path.len() > MAX_PATH || path.contains(&0) || data.is_empty() || data.len() > MAX_WRITE {
        return Err(Error::InvalidPath);
    }
    let path = path.strip_prefix(b"/").unwrap_or(path);
    if path.is_empty() || path.ends_with(b"/") { return Err(Error::InvalidPath); }

    let mut mbr = [0u8; 512];
    read_sector(0, &mut mbr)?;
    let partition = find_fat32_partition(&mbr)?;
    let mut bpb = [0u8; 512];
    read_sector(partition.first_lba, &mut bpb)?;
    validate_fat32_boot_sector(&bpb, partition)?;
    let spc = bpb[13] as u32;
    let reserved = u16::from_le_bytes([bpb[14], bpb[15]]) as u32;
    let fats = bpb[16] as u32;
    let fat_size = le32(&bpb, 36);
    let total = le32(&bpb, 32);
    let data_start = fats.checked_mul(fat_size).and_then(|n| reserved.checked_add(n))
        .ok_or(Error::InvalidFat32BootSector)?;
    if spc == 0 || data_start >= total || fats == 0 {
        return Err(Error::InvalidFat32BootSector);
    }

    let mut components = path.split(|b| *b == b'/').peekable();
    let mut directory = le32(&bpb, 44);
    let mut final_component = None;
    while let Some(component) = components.next() {
        if component.is_empty() || component == b"." || component == b".." || component.len() > 255 {
            return Err(Error::InvalidPath);
        }
        if components.peek().is_none() { final_component = Some(component); break; }
        directory = fat32_find_entry(partition.first_lba, spc, reserved, fat_size, data_start,
            total, directory, component, true).ok_or(Error::NotFound)?.0;
    }
    let short = fat32_short_name(final_component.ok_or(Error::InvalidPath)?)?;
    let (old_first, old_size, entry_lba, entry_offset) = fat32_find_short_location(
        partition.first_lba, spc, reserved, fat_size, data_start, total, directory, &short)?;

    // Snapshot the previous chain before changing metadata. If the old chain is
    // malformed or exceeds our bound, refuse the write without modifying the disk.
    let mut old_clusters = [0u32; MAX_FILE_CLUSTERS];
    let mut old_count = 0usize;
    if old_first >= 2 {
        let mut current = old_first;
        loop {
            if old_count == MAX_FILE_CLUSTERS { return Err(Error::Unsupported); }
            old_clusters[old_count] = current;
            old_count += 1;
            match fat32_next_cluster(partition.first_lba, reserved, fat_size, current)? {
                Some(next) => current = next,
                None => break,
            }
        }
    } else if old_first != 0 || old_size != 0 {
        return Err(Error::InvalidFat32BootSector);
    }

    let cluster_bytes = (spc as usize).checked_mul(512).ok_or(Error::InvalidFat32BootSector)?;
    let needed = data.len().checked_add(cluster_bytes - 1)
        .ok_or(Error::InvalidPath)? / cluster_bytes;
    if needed == 0 || needed > 8 { return Err(Error::Unsupported); }
    let cluster_count = (total - data_start) / spc;
    let mut new_clusters = [0u32; 8];
    let mut found = 0usize;
    let mut cached_fat_sector = u32::MAX;
    let mut scan_sector = [0u8; 512];
    for candidate in 2..cluster_count.saturating_add(2) {
        if found == needed { break; }
        let byte = candidate.checked_mul(4).ok_or(Error::InvalidFat32BootSector)?;
        let sector_index = byte / 512;
        if sector_index >= fat_size { return Err(Error::InvalidFat32BootSector); }
        if sector_index != cached_fat_sector {
            let lba = partition.first_lba.checked_add(reserved)
                .and_then(|n| n.checked_add(sector_index)).ok_or(Error::InvalidFat32BootSector)?;
            read_sector(lba, &mut scan_sector)?;
            cached_fat_sector = sector_index;
        }
        let offset = (byte % 512) as usize;
        let value = u32::from_le_bytes([
            scan_sector[offset], scan_sector[offset + 1],
            scan_sector[offset + 2], scan_sector[offset + 3],
        ]) & 0x0FFF_FFFF;
        if value == 0 {
            new_clusters[found] = candidate;
            found += 1;
        }
    }
    if found != needed { return Err(Error::NoSpace); }

    // Write all file data first. The final sector is zero-padded so shorter
    // replacements cannot expose stale bytes beyond the recorded file length.
    let mut copied = 0usize;
    for cluster in new_clusters.iter().take(needed) {
        let first = data_start.checked_add((*cluster - 2).checked_mul(spc)
            .ok_or(Error::InvalidFat32BootSector)?).ok_or(Error::InvalidFat32BootSector)?;
        if first.checked_add(spc).is_none_or(|end| end > total) {
            return Err(Error::InvalidFat32BootSector);
        }
        for sector_index in 0..spc {
            if copied >= data.len() { break; }
            let mut contents = [0u8; 512];
            let count = core::cmp::min(512, data.len() - copied);
            contents[..count].copy_from_slice(&data[copied..copied + count]);
            let lba = partition.first_lba.checked_add(first)
                .and_then(|n| n.checked_add(sector_index)).ok_or(Error::InvalidFat32BootSector)?;
            write_sector(lba, &contents)?;
            copied += count;
        }
    }
    if copied != data.len() { return Err(Error::InvalidFat32BootSector); }

    // Link the new chain in every FAT copy, preserving each entry's reserved high nibble.
    for index in 0..needed {
        let cluster = new_clusters[index];
        let next = if index + 1 == needed { 0x0FFF_FFFF } else { new_clusters[index + 1] };
        let byte = cluster.checked_mul(4).ok_or(Error::InvalidFat32BootSector)?;
        let fat_sector = byte / 512;
        let offset = (byte % 512) as usize;
        for copy in 0..fats {
            let lba = partition.first_lba.checked_add(reserved)
                .and_then(|n| n.checked_add(copy.checked_mul(fat_size)?))
                .and_then(|n| n.checked_add(fat_sector)).ok_or(Error::InvalidFat32BootSector)?;
            let mut sector = [0u8; 512];
            read_sector(lba, &mut sector)?;
            let previous = u32::from_le_bytes([
                sector[offset], sector[offset + 1], sector[offset + 2], sector[offset + 3],
            ]);
            let updated = (previous & 0xF000_0000) | (next & 0x0FFF_FFFF);
            sector[offset..offset + 4].copy_from_slice(&updated.to_le_bytes());
            write_sector(lba, &sector)?;
        }
    }

    // Invalidate FSInfo hints; the allocator will rescan the FAT on its next request.
    let fsinfo_sector = u16::from_le_bytes([bpb[48], bpb[49]]) as u32;
    if fsinfo_sector != 0 && fsinfo_sector != 0xFFFF && fsinfo_sector < reserved {
        let fsinfo_lba = partition.first_lba.checked_add(fsinfo_sector).ok_or(Error::InvalidFat32BootSector)?;
        let mut fsinfo = [0u8; 512];
        read_sector(fsinfo_lba, &mut fsinfo)?;
        if le32(&fsinfo, 0) == 0x4161_5252 && le32(&fsinfo, 484) == 0x6141_7272
            && le32(&fsinfo, 508) == 0xAA55_0000 {
            fsinfo[488..492].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            fsinfo[492..496].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            write_sector(fsinfo_lba, &fsinfo)?;
        }
    }

    // Publish the new chain and size atomically at the directory-entry level.
    let mut directory_sector = [0u8; 512];
    read_sector(entry_lba, &mut directory_sector)?;
    let entry = &mut directory_sector[entry_offset..entry_offset + 32];
    entry[20..22].copy_from_slice(&((new_clusters[0] >> 16) as u16).to_le_bytes());
    entry[26..28].copy_from_slice(&(new_clusters[0] as u16).to_le_bytes());
    entry[28..32].copy_from_slice(&(data.len() as u32).to_le_bytes());
    write_sector(entry_lba, &directory_sector)?;

    // Only after publishing the replacement do we release the old chain. A power
    // loss before this point may leak clusters, but cannot expose a half-written file.
    for cluster in old_clusters.iter().take(old_count) {
        let byte = cluster.checked_mul(4).ok_or(Error::InvalidFat32BootSector)?;
        let fat_sector = byte / 512;
        let offset = (byte % 512) as usize;
        for copy in 0..fats {
            let lba = partition.first_lba.checked_add(reserved)
                .and_then(|n| n.checked_add(copy.checked_mul(fat_size)?))
                .and_then(|n| n.checked_add(fat_sector)).ok_or(Error::InvalidFat32BootSector)?;
            let mut sector = [0u8; 512];
            read_sector(lba, &mut sector)?;
            let previous = u32::from_le_bytes([
                sector[offset], sector[offset + 1], sector[offset + 2], sector[offset + 3],
            ]);
            sector[offset..offset + 4]
                .copy_from_slice(&(previous & 0xF000_0000).to_le_bytes());
            write_sector(lba, &sector)?;
        }
    }
    Ok(data.len())
}

/// Enumerate one FAT32 directory as newline-separated UTF-8 names. Directories carry a trailing slash.
pub fn list_rootfs_directory(path: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    const MAX_PATH: usize = 128;
    if path.len() > MAX_PATH || output.is_empty() || path.contains(&0) { return Err(Error::InvalidPath); }
    let path = path.strip_prefix(b"/").unwrap_or(path);
    let mut mbr = [0u8;512];
    read_sector(0,&mut mbr)?;
    let partition = find_fat32_partition(&mbr)?;
    let mut bpb = [0u8;512];
    read_sector(partition.first_lba,&mut bpb)?;
    validate_fat32_boot_sector(&bpb,partition)?;
    let spc=bpb[13] as u32;
    let reserved=u16::from_le_bytes([bpb[14],bpb[15]]) as u32;
    let fat_size=le32(&bpb,36);
    let data_start=(bpb[16] as u32).checked_mul(fat_size).and_then(|n|reserved.checked_add(n)).ok_or(Error::InvalidFat32BootSector)?;
    let total=le32(&bpb,32);
    if spc==0 || data_start>=total { return Err(Error::InvalidFat32BootSector); }
    let mut directory=le32(&bpb,44);
    if !path.is_empty() {
        for component in path.split(|b|*b==b'/') {
            if component.is_empty() || component==b"." || component==b".." || component.len()>255 { return Err(Error::InvalidPath); }
            directory=fat32_find_entry(partition.first_lba,spc,reserved,fat_size,data_start,total,directory,component,true).ok_or(Error::NotFound)?.0;
        }
    }
    let mut written=0usize;
    let mut cluster=directory;
    for _ in 0..128 {
        if cluster<2 { return Err(Error::InvalidFat32BootSector); }
        let first=data_start.checked_add((cluster-2).checked_mul(spc).ok_or(Error::InvalidFat32BootSector)?).ok_or(Error::InvalidFat32BootSector)?;
        if first.checked_add(spc).is_none_or(|end|end>total) { return Err(Error::InvalidFat32BootSector); }
        let mut lfn=[0xFFFFu16;260];
        let mut expected=0u8;
        let mut checksum=0u8;
        for sector_index in 0..spc {
            let mut sector=[0u8;512];
            read_sector(partition.first_lba.checked_add(first).and_then(|n|n.checked_add(sector_index)).ok_or(Error::InvalidFat32BootSector)?,&mut sector)?;
            for entry in sector.chunks_exact(32) {
                if entry[0]==0 { return Ok(written); }
                if entry[0]==0xE5 { expected=0; continue; }
                if entry[11]==0x0F {
                    let ordinal=entry[0]&0x1F;
                    if entry[0]&0x40!=0 { expected=ordinal; checksum=entry[13]; lfn.fill(0xFFFF); }
                    if ordinal==0 || ordinal>20 || ordinal!=expected || entry[13]!=checksum || entry[12]!=0 || u16::from_le_bytes([entry[26],entry[27]])!=0 { expected=0; continue; }
                    let offsets=[1usize,3,5,7,9,14,16,18,20,22,24,28,30];
                    let base=(ordinal as usize-1)*13;
                    for (i,offset) in offsets.iter().enumerate() { lfn[base+i]=u16::from_le_bytes([entry[*offset],entry[*offset+1]]); }
                    expected-=1;
                    continue;
                }
                if entry[11]&0x08!=0 || entry[11]&0xC0!=0 { expected=0; continue; }
                if entry[0]==b'.' { expected=0; continue; }
                let is_dir=entry[11]&0x10!=0;
                let valid_lfn=expected==0 && fat32_lfn_checksum(&entry[..11])==checksum;
                let start=written;
                if !valid_lfn || !fat32_emit_lfn(&lfn,output,&mut written)? {
                    written=start;
                    let mut n=0usize;
                    for byte in &entry[..8] { if *byte!=b' ' { if written>=output.len(){return Err(Error::BufferTooSmall)} output[written]=byte.to_ascii_lowercase(); written+=1; n+=1; } }
                    if entry[8..11].iter().any(|b|*b!=b' ') {
                        if written>=output.len(){return Err(Error::BufferTooSmall)} output[written]=b'.'; written+=1;
                        for byte in &entry[8..11] { if *byte!=b' ' { if written>=output.len(){return Err(Error::BufferTooSmall)} output[written]=byte.to_ascii_lowercase(); written+=1; } }
                    }
                    let _=n;
                }
                expected=0;
                if is_dir { if written>=output.len(){return Err(Error::BufferTooSmall)} output[written]=b'/'; written+=1; }
                if written>=output.len(){return Err(Error::BufferTooSmall)} output[written]=b'\\n'; written+=1;
            }
        }
        match fat32_next_cluster(partition.first_lba,reserved,fat_size,cluster)? { Some(next)=>cluster=next, None=>return Ok(written) }
    }
    Err(Error::InvalidFat32BootSector)
}

/// Reads the real /etc/os-release payload via its stable 8.3 mirror in the FAT32 volume.
fn verify_rootfs_os_release() -> bool {
    let mut mbr = [0u8; 512];
    if read_sector(0, &mut mbr).is_err() { return false; }
    let partition = match find_fat32_partition(&mbr) { Ok(p) => p, Err(_) => return false };
    let mut bpb = [0u8; 512];
    if read_sector(partition.first_lba, &mut bpb).is_err() || validate_fat32_boot_sector(&bpb, partition).is_err() { return false; }
    let spc = bpb[13] as u32;
    let reserved = u16::from_le_bytes([bpb[14], bpb[15]]) as u32;
    let fats = bpb[16] as u32;
    let fat_size = le32(&bpb, 36);
    let root_cluster = le32(&bpb, 44);
    let fat_start = reserved;
    let Some(data_start) = fats.checked_mul(fat_size).and_then(|n| reserved.checked_add(n)) else { return false; };
    if data_start >= le32(&bpb, 32) { return false; }
    let (etc_cluster, _) = match fat32_find_entry(partition.first_lba, spc, fat_start, fat_size, data_start, le32(&bpb, 32), root_cluster, b"ETC        ", true) {
        Some(v) => v, None => return false
    };
    let (file_cluster, file_size) = match fat32_find_entry(partition.first_lba, spc, fat_start, fat_size, data_start, le32(&bpb, 32), etc_cluster, b"OSREL   TXT", false) {
        Some(v) if v.0 >= 2 && v.1 > 0 && v.1 <= 512 => v, _ => return false
    };
    let Some(file_sector) = file_cluster.checked_sub(2).and_then(|n| n.checked_mul(spc)).and_then(|n| data_start.checked_add(n)) else { return false; };
    let Some(lba) = partition.first_lba.checked_add(file_sector) else { return false; };
    let mut contents = [0u8; 512];
    if read_sector(lba, &mut contents).is_err() { return false; }
    let needle = b"PRETTY_NAME=\"EXILE OS Nebula\"";
    contents[..file_size as usize].windows(needle.len()).any(|w| w == needle)
}

#[cfg(ata_pio_test)]
pub fn run_test() {
    let mut sector=[0u8;512];
    if let Err(error)=read_sector(0,&mut sector) {
        crate::fail(match error {
            Error::InvalidLba=>"ATA invalid LBA", Error::NoDevice=>"ATA disk not present",
            Error::Timeout=>"ATA controller timeout", Error::DeviceFault(_)=>"ATA device fault",
            Error::DeviceError(_)=>"ATA device error", _=>"ATA MBR read failed",
        });
    }
    if sector[510]!=0x55 || sector[511]!=0xAA { crate::fail("ATA MBR signature"); }
    if let Err(error)=read_sector(1,&mut sector) {
        crate::fail(match error {
            Error::InvalidLba=>"ATA invalid LBA", Error::NoDevice=>"ATA disk not present",
            Error::Timeout=>"ATA controller timeout", Error::DeviceFault(_)=>"ATA device fault",
            Error::DeviceError(_)=>"ATA device error", _=>"ATA sector read failed",
        });
    }
    if let Err(error)=read_sector(0,&mut sector) {
        crate::fail(match error {
            Error::InvalidLba=>"ATA invalid LBA", Error::NoDevice=>"ATA disk not present",
            Error::Timeout=>"ATA controller timeout", Error::DeviceFault(_)=>"ATA device fault",
            Error::DeviceError(_)=>"ATA device error", _=>"ATA MBR reread failed",
        });
    }
    let partition=match find_fat32_partition(&sector) {
        Ok(partition)=>partition, Err(_)=>crate::fail("ATA FAT32 partition discovery"),
    };
    if partition.first_lba!=2048 || partition.sectors==0 { crate::fail("ATA partition bounds"); }
    if let Err(error)=read_sector(partition.first_lba,&mut sector) {
        crate::fail(match error {
            Error::InvalidLba=>"ATA invalid LBA", Error::NoDevice=>"ATA disk not present",
            Error::Timeout=>"ATA controller timeout", Error::DeviceFault(_)=>"ATA device fault",
            Error::DeviceError(_)=>"ATA device error", _=>"ATA FAT32 boot read failed",
        });
    }
    if validate_fat32_boot_sector(&sector,partition).is_err() {
        crate::fail("ATA FAT32 BPB validation");
    }
    if !verify_rootfs_os_release() { crate::fail("ATA FAT32 /etc/os-release read"); }
    for byte in b"OMNI8 ATA: real FAT32 /etc/os-release read verified\n" { crate::putc(*byte); }
}

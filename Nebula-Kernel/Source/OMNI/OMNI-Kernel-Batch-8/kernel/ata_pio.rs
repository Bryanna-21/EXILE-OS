//! Bounded ATA PIO (primary-channel, master, LBA28) block read path.
//! Early-boot polling driver for QEMU's IDE compatibility device; no DMA or SMP support.
use core::arch::asm;

const DATA:u16=0x1F0; const ERROR:u16=0x1F1; const COUNT:u16=0x1F2;
const LBA0:u16=0x1F3; const LBA1:u16=0x1F4; const LBA2:u16=0x1F5;
const DRIVE:u16=0x1F6; const STATUS:u16=0x1F7; const COMMAND:u16=0x1F7;
const ALT_STATUS:u16=0x3F6; const BSY:u8=0x80; const DRQ:u8=0x08;
const ERR:u8=0x01; const DF:u8=0x20; const POLL_LIMIT:usize=1_000_000;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Error { InvalidLba, NoDevice, Timeout, DeviceFault(u8), DeviceError(u8), InvalidMbr, NoFat32Partition, InvalidFat32BootSector }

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
    let _=wait_ready(false)?;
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
    if &sector[..8]!=b"EXILEATA" { crate::fail("ATA sector payload"); }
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
    out!("OMNI8 ATA: sector reads, MBR partition and FAT32 BPB verified\\n");
}

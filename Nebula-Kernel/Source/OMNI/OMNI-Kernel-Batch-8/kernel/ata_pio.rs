//! Bounded ATA PIO (primary-channel, master, LBA28) block read path.
//! Early-boot polling driver for QEMU's IDE compatibility device; no DMA or SMP support.
use core::arch::asm;

const DATA:u16=0x1F0; const ERROR:u16=0x1F1; const COUNT:u16=0x1F2;
const LBA0:u16=0x1F3; const LBA1:u16=0x1F4; const LBA2:u16=0x1F5;
const DRIVE:u16=0x1F6; const STATUS:u16=0x1F7; const COMMAND:u16=0x1F7;
const ALT_STATUS:u16=0x3F6; const BSY:u8=0x80; const DRQ:u8=0x08;
const ERR:u8=0x01; const DF:u8=0x20; const POLL_LIMIT:usize=1_000_000;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Error { InvalidLba, NoDevice, Timeout, DeviceFault(u8), DeviceError(u8) }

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
            Error::DeviceError(_)=>"ATA device error",
        });
    }
    if sector[510]!=0x55 || sector[511]!=0xAA { crate::fail("ATA MBR signature"); }
    if let Err(error)=read_sector(1,&mut sector) {
        crate::fail(match error {
            Error::InvalidLba=>"ATA invalid LBA", Error::NoDevice=>"ATA disk not present",
            Error::Timeout=>"ATA controller timeout", Error::DeviceFault(_)=>"ATA device fault",
            Error::DeviceError(_)=>"ATA device error",
        });
    }
    if &sector[..8]!=b"EXILEATA" { crate::fail("ATA sector payload"); }
    crate::out!("OMNI8 ATA: primary-master LBA28 reads verified\\n");
}

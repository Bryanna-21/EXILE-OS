//! Kernel-owned root VFS mount boundary for the ATA-backed FAT32 root volume.
use core::hint::spin_loop;
use core::sync::atomic::{AtomicU8, Ordering};

use super::ata_pio::{self, Error};

const UNMOUNTED: u8 = 0;
const MOUNTING: u8 = 1;
const MOUNTED: u8 = 2;
static ROOT_STATE: AtomicU8 = AtomicU8::new(UNMOUNTED);

/// Mount the validated FAT32 root volume. Returns true only for the call that mounts it.
pub fn mount() -> Result<bool, Error> {
    match ROOT_STATE.load(Ordering::Acquire) {
        MOUNTED => return Ok(false),
        MOUNTING => {
            for _ in 0..1_000_000 {
                spin_loop();
                match ROOT_STATE.load(Ordering::Acquire) {
                    MOUNTED => return Ok(false),
                    UNMOUNTED => return mount(),
                    _ => {}
                }
            }
            return Err(Error::Timeout);
        }
        _ => {}
    }
    if ROOT_STATE.compare_exchange(
        UNMOUNTED, MOUNTING, Ordering::AcqRel, Ordering::Acquire
    ).is_err() {
        return mount();
    }
    match ata_pio::mount_rootfs() {
        Ok(()) => {
            ROOT_STATE.store(MOUNTED, Ordering::Release);
            Ok(true)
        }
        Err(error) => {
            ROOT_STATE.store(UNMOUNTED, Ordering::Release);
            Err(error)
        }
    }
}

fn require_mount() -> Result<(), Error> {
    let _ = mount()?;
    Ok(())
}

/// Read a file through the mounted root filesystem.
pub fn read_file(path: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    require_mount()?;
    ata_pio::read_rootfs_file(path, output)
}

/// Enumerate a directory through the mounted root filesystem.
pub fn list_directory(path: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    require_mount()?;
    ata_pio::list_rootfs_directory(path, output)
}

/// Replace an existing short-name file through the mounted root filesystem.
pub fn replace_file(path: &[u8], data: &[u8]) -> Result<usize, Error> {
    require_mount()?;
    ata_pio::write_rootfs_file(path, data)
}

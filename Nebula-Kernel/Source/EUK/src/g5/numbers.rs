//! Stable ABI v1 numbers. 0..=4 are D5's existing calls and retain their exact meanings.

pub const SYS_EXIT:u16=0;
pub const SYS_YIELD:u16=1;
pub const SYS_SLEEP_TICKS:u16=2;
pub const SYS_GETPID:u16=3;
pub const SYS_WRITE:u16=4;
/// G5 extension numbers; D5 does not currently implement these handlers.
pub const SYS_CLOCK_GET:u16=5;
pub const SYS_ABI_VERSION:u16=6;
pub const SYS_HANDLE_CLOSE:u16=7;
pub const SYS_VM_QUERY:u16=8;
pub const D5_LAST:u16=4;
pub const CORE_LAST:u16=8;
pub const RESERVED_FIRST:u16=0x10;
pub const RESERVED_LAST:u16=0x3f;
/// B3 owns 0x40..=0x48. G5 routes these to B3; it does not define a second IPC ABI.
pub const IPC_FIRST:u16=0x40;
pub const IPC_LAST:u16=0x48;
pub const EXTENSION_FIRST:u16=0x49;
pub const MAX:u16=127;
pub const fn is_reserved(n:u16)->bool{n>=RESERVED_FIRST&&n<=RESERVED_LAST}
pub const fn is_ipc(n:u16)->bool{n>=IPC_FIRST&&n<=IPC_LAST}
pub const fn is_d5(n:u16)->bool{n<=D5_LAST}
pub const fn is_defined_core(n:u16)->bool{n<=CORE_LAST}
pub const fn in_abi_range(n:u16)->bool{n<=MAX}

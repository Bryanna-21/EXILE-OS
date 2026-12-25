//! Stable ABI v1 numbers. 0..=4 are D5's existing calls and retain their exact meanings.

pub const SYS_EXIT: u16 = 0;
pub const SYS_YIELD: u16 = 1;
pub const SYS_SLEEP_TICKS: u16 = 2;
pub const SYS_GETPID: u16 = 3;
pub const SYS_WRITE: u16 = 4;
/// G5 extension numbers; D5 does not currently implement these handlers.
pub const SYS_CLOCK_GET: u16 = 5;
pub const SYS_ABI_VERSION: u16 = 6;
pub const SYS_HANDLE_CLOSE: u16 = 7;
pub const SYS_VM_QUERY: u16 = 8;
pub const D5_LAST: u16 = 4;
pub const CORE_LAST: u16 = 8;
pub const RESERVED_FIRST: u16 = 0x10;
pub const RESERVED_LAST: u16 = 0x3f;
/// B3 owns 0x40..=0x48. G5 routes these to the legacy B3 implementation.
pub const B3_IPC_FIRST: u16 = 0x40;
pub const B3_IPC_LAST: u16 = 0x48;
/// G5 v1 D6 capability IPC calls. These are distinct from both legacy B3 and D5's
/// fixture-local 5..=12 numbers; only registered, policy-authorized handlers may execute them.
pub const D6_IPC_SEND: u16 = 0x49;
pub const D6_IPC_RECEIVE: u16 = 0x4A;
pub const D6_IPC_SEND_HANDLE: u16 = 0x4B;
pub const D6_IPC_RECEIVE_TIMED: u16 = 0x4C;
pub const D6_IPC_SEND_GRANT: u16 = 0x4D;
pub const D6_IPC_RECEIVE_GRANT: u16 = 0x4E;
pub const D6_IPC_CANCEL: u16 = 0x4F;
pub const D6_IPC_CLOSE: u16 = 0x50;
pub const D6_IPC_FIRST: u16 = D6_IPC_SEND;
pub const D6_IPC_LAST: u16 = D6_IPC_CLOSE;
/// Extension handlers begin after the reserved D6 IPC ABI range.
pub const EXTENSION_FIRST: u16 = 0x51;
pub const MAX: u16 = 127;

pub const fn is_reserved(n: u16) -> bool {
    n >= RESERVED_FIRST && n <= RESERVED_LAST
}

pub const fn is_b3_ipc(n: u16) -> bool {
    n >= B3_IPC_FIRST && n <= B3_IPC_LAST
}

pub const fn is_d6_ipc(n: u16) -> bool {
    n >= D6_IPC_FIRST && n <= D6_IPC_LAST
}

pub const fn is_ipc(n: u16) -> bool {
    is_b3_ipc(n) || is_d6_ipc(n)
}

pub const fn is_d5(n: u16) -> bool {
    n <= D5_LAST
}

pub const fn is_defined_core(n: u16) -> bool {
    n <= CORE_LAST
}

pub const fn in_abi_range(n: u16) -> bool {
    n <= MAX
}

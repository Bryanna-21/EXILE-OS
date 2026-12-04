# EUK syscall ABI v1

## Register convention

The existing D5 x86-64 convention is normative:

- RAX: syscall number on entry; signed result on return.
- RDI, RSI, RDX, R10, R8, R9: arguments 0 through 5.
- Errors: negative errno values in RAX.
- User pointers: must be validated against the calling process's address space before any access.

The G5 ABI version is `1.0`, encoded as `(major << 16) | minor`. A peer must have the same major version and a minor version at least as new as the requested minimum.

## Stable syscall numbers

| Number | Name | Owner |
|---:|---|---|
| `0` | `exit` | D5 |
| `1` | `yield` | D5 |
| `2` | `sleep_ticks` | D5 |
| `3` | `getpid` | D5 |
| `4` | `write` | D5 |
| `5` | `clock_get` | G5 extension |
| `6` | `abi_version` | G5 extension |
| `7` | `handle_close` | G5 extension; must resolve in caller's handle table |
| `8` | `vm_query` | G5 extension; backend must query only caller's address space |
| `0x10..=0x3f` | Reserved | Reject |
| `0x40..=0x48` | B3 IPC ABI | Existing B3 dispatcher |
| `0x49..=0x7f` | Extension space | Default deny unless registered and allowed by policy |

Numbers `0..=4` are retained exactly from D5. They are not re-registered in the G5 extension registry. B3's IPC numbers remain unchanged.

## Error convention

G5 returns negative errno-style values. The extension handlers use the common `Errno` mapping in `errors.rs`. A successful value greater than `i64::MAX` is rejected as `Invalid`, because it would otherwise appear negative to user code.

## Argument rules

Numbers must fit in `u16` and lie below 128. Reserved numbers are rejected before dispatch. Integer conversions are checked. Pointer/length pairs are validated using D5's user range and address-space-aware `UserMemory` interface. A string must contain a NUL byte within the caller-provided bounded output capacity.

## Compatibility

Unknown numbers return `NotSupported` (`-38`). A major ABI mismatch is not compatible. Reserved ranges are not silently reused. New syscalls require a new stable number and explicit per-process policy enablement.

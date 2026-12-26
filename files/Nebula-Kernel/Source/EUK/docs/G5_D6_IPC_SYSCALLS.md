# G5 handlers for D6 IPC

Source: `src/g5/d6_ipc.rs` (compiled when both G5 and D6 are enabled).

| Number | Call | State |
|---|---|---|
| 0x49 | send (wire message, including capability transfers) | handler, hosted tests |
| 0x4A | receive, non-blocking; capacity >= 176 bytes | handler, hosted tests |
| 0x4F | cancel | handler, not separately tested at this layer |
| 0x50 | close | handler, hosted tests |
| 0x4B-0x4E | send-handle, timed receive, grant send/receive | not registered; rejected |

Registers: RDI handle, RSI buffer, RDX length or capacity.

**Not wired into the live SYSCALL entry.** No booted image calls these handlers yet.
The ring-3 QEMU test exercises D6 through the K3 runtime's own syscall path instead.
To wire them in, the production trap path must build `D6IpcServices` under the D6 lock,
call `handle_g5_d6_ipc`, and give each process a `SyscallPolicy`.
The wire format carries no sender identity, so a receiver cannot learn who sent a message.

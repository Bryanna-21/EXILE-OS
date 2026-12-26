//! Real G5 handlers for the non-blocking D6 capability IPC calls.
//!
//! [`D6IpcServices`] borrows the kernel-owned D6 `Ipc` state, scheduler/sync environment and the
//! caller's user memory. It creates no second IPC store. The D6 owner is derived only from the
//! trusted [`ProcessIdentity`]; no syscall argument names a process.
//!
//! Register ABI (handle in RDI, buffer in RSI, length/capacity in RDX):
//! * `D6_IPC_SEND`: buffer holds a D6 wire message (capability transfers included); returns the
//!   message id.
//! * `D6_IPC_RECEIVE`: capacity must be at least [`MAX_WIRE`]; returns the bytes written.
//! * `D6_IPC_CANCEL`, `D6_IPC_CLOSE`: handle only; return 0.
//!
//! Blocking, timed and grant calls are deliberately not registered: they need scheduler
//! suspension that this adapter does not perform, so they are rejected.
//!
//! The caller must hold the D6 lock for the whole call, which also keeps the caller's mappings
//! stable between the writability check and the copy-out.

use crate::d6::handle::Handle;
use crate::d6::ipc::Ipc;
use crate::d6::ipc_message::{HEADER_LEN, MAX_PAYLOAD, MAX_TRANSFERS, TRANSFER_LEN};
use crate::d6::ipc_wait::Env;
use crate::d6::object::{Error, Owner};
use crate::g5::{
    arguments::SyscallArgs, errors::Errno, numbers, process_identity::ProcessIdentity,
    service::KernelServices, syscall_registry::Registry, user_range::validate_user_range,
};
use crate::process::Pid;
use crate::usermode::UserMemory;

/// Largest encoded D6 message.
pub const MAX_WIRE: usize = HEADER_LEN + MAX_TRANSFERS * TRANSFER_LEN + MAX_PAYLOAD;

pub struct D6IpcServices<'a, 'e, M: UserMemory, const N: usize, const S: usize> {
    pub ipc: &'a mut Ipc,
    pub env: Env<'e, N, S>,
    pub memory: &'a mut M,
}

fn errno(error: Error) -> Errno {
    match error {
        Error::BadHandle | Error::Stale | Error::Revoked | Error::WrongKind => Errno::BadHandle,
        Error::RightsDenied
        | Error::RightsEscalation
        | Error::NotOwner
        | Error::NoSuchProcess
        | Error::ReservedOwner => Errno::Permission,
        Error::QueueFull | Error::QueueEmpty | Error::WouldBlock => Errno::Again,
        Error::PeerClosed | Error::EndpointClosed => Errno::Io,
        Error::Cancelled => Errno::Interrupted,
        Error::HandlesExhausted | Error::DestinationFull => Errno::TooManyFiles,
        Error::CapsExhausted | Error::ObjectsExhausted | Error::QuotaExceeded => Errno::NoMemory,
        Error::Busy => Errno::Busy,
        _ => Errno::Invalid,
    }
}

fn owner(caller: ProcessIdentity) -> Result<Owner, Errno> {
    Owner::from_pid(Pid(caller.pid())).map_err(errno)
}

impl<M: UserMemory, const N: usize, const S: usize> KernelServices
    for D6IpcServices<'_, '_, M, N, S>
{
    fn process_id(&mut self, caller: ProcessIdentity) -> Result<u64, Errno> {
        Ok(caller.pid())
    }
    fn exit_process(&mut self, _: ProcessIdentity, _: i32) -> Result<(), Errno> {
        Err(Errno::NotSupported)
    }
    fn yield_current(&mut self, _: ProcessIdentity) -> Result<(), Errno> {
        Err(Errno::NotSupported)
    }
    fn monotonic_time(&mut self, _: ProcessIdentity) -> Result<u64, Errno> {
        Err(Errno::NotSupported)
    }
    fn memory_query(&mut self, _: ProcessIdentity, _: u64) -> Result<u64, Errno> {
        Err(Errno::NotSupported)
    }

    fn close_handle(&mut self, caller: ProcessIdentity, handle: u32) -> Result<(), Errno> {
        self.ipc
            .close_handle(&mut self.env, owner(caller)?, Handle::from_raw(handle))
            .map_err(errno)
    }

    fn ipc_send(
        &mut self,
        caller: ProcessIdentity,
        handle: u32,
        address: u64,
        len: usize,
    ) -> Result<u64, Errno> {
        if !(HEADER_LEN..=MAX_WIRE).contains(&len) {
            return Err(Errno::Invalid);
        }
        validate_user_range(address, len).map_err(|_| Errno::Fault)?;
        let owner = owner(caller)?;
        let mut wire = [0u8; MAX_WIRE];
        self.memory
            .copy_from_user(address, &mut wire[..len])
            .map_err(|_| Errno::Fault)?;
        self.ipc
            .send_wire(&mut self.env, owner, Handle::from_raw(handle), &wire[..len])
            .map(|id| id.0)
            .map_err(errno)
    }

    fn ipc_receive(
        &mut self,
        caller: ProcessIdentity,
        handle: u32,
        address: u64,
        capacity: usize,
    ) -> Result<u64, Errno> {
        // Every check that can fail on the user buffer happens before the dequeue, so a bad
        // buffer never consumes a message or installs transferred capabilities.
        if capacity < MAX_WIRE {
            return Err(Errno::Invalid);
        }
        validate_user_range(address, MAX_WIRE).map_err(|_| Errno::Fault)?;
        self.memory
            .check(address, MAX_WIRE as u64, true)
            .map_err(|_| Errno::Fault)?;
        let message = self
            .ipc
            .recv(&mut self.env, owner(caller)?, Handle::from_raw(handle))
            .map_err(errno)?;
        let mut wire = [0u8; MAX_WIRE];
        let len = message.encode(&mut wire).map_err(errno)?;
        self.memory
            .copy_to_user(address, &wire[..len])
            .map_err(|_| Errno::Fault)?;
        Ok(len as u64)
    }

    fn ipc_cancel(&mut self, caller: ProcessIdentity, handle: u32) -> Result<(), Errno> {
        self.ipc
            .cancel_endpoint(&mut self.env, owner(caller)?, Handle::from_raw(handle))
            .map(|_| ())
            .map_err(errno)
    }
}

fn handle_arg(args: &SyscallArgs) -> Result<u32, Errno> {
    match u32::try_from(args.values[0]) {
        Ok(handle) if handle != 0 => Ok(handle),
        _ => Err(Errno::BadHandle),
    }
}

fn send(s: &mut dyn KernelServices, p: ProcessIdentity, a: &SyscallArgs) -> Result<u64, Errno> {
    s.ipc_send(p, handle_arg(a)?, a.values[1], a.usize_arg(2)?)
}
fn receive(s: &mut dyn KernelServices, p: ProcessIdentity, a: &SyscallArgs) -> Result<u64, Errno> {
    s.ipc_receive(p, handle_arg(a)?, a.values[1], a.usize_arg(2)?)
}
fn cancel(s: &mut dyn KernelServices, p: ProcessIdentity, a: &SyscallArgs) -> Result<u64, Errno> {
    s.ipc_cancel(p, handle_arg(a)?).map(|()| 0)
}
fn close(s: &mut dyn KernelServices, p: ProcessIdentity, a: &SyscallArgs) -> Result<u64, Errno> {
    s.close_handle(p, handle_arg(a)?).map(|()| 0)
}

/// Registers exactly the implemented D6 calls.
pub fn register<const R: usize>(registry: &mut Registry<R>) -> Result<(), Errno> {
    registry.register(numbers::D6_IPC_SEND, send)?;
    registry.register(numbers::D6_IPC_RECEIVE, receive)?;
    registry.register(numbers::D6_IPC_CANCEL, cancel)?;
    registry.register(numbers::D6_IPC_CLOSE, close)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::d6::ipc::testutil::Rig;
    use crate::g5::{
        integration::handle_g5_d6_ipc,
        owner_context::{ThreadOwnerResolver, TrustedCaller, current_caller},
        policy::SyscallPolicy,
    };
    use crate::usermode::{SyscallError, USER_START, build_user_frame};

    const BASE: u64 = USER_START;
    const SIZE: usize = 4096;

    struct Mem {
        bytes: [u8; SIZE],
        writable: bool,
    }
    impl Mem {
        fn at(&self, start: u64, len: u64) -> Result<usize, SyscallError> {
            let offset = start.checked_sub(BASE).ok_or(SyscallError::Fault)?;
            match offset.checked_add(len) {
                Some(end) if end <= SIZE as u64 => Ok(offset as usize),
                _ => Err(SyscallError::Fault),
            }
        }
    }
    impl UserMemory for Mem {
        fn check(&self, start: u64, len: u64, write: bool) -> Result<(), SyscallError> {
            if write && !self.writable {
                return Err(SyscallError::Fault);
            }
            self.at(start, len).map(|_| ())
        }
        fn copy_from_user(&self, src: u64, dst: &mut [u8]) -> Result<(), SyscallError> {
            let at = self.at(src, dst.len() as u64)?;
            dst.copy_from_slice(&self.bytes[at..at + dst.len()]);
            Ok(())
        }
        fn copy_to_user(&mut self, dst: u64, src: &[u8]) -> Result<(), SyscallError> {
            self.check(dst, src.len() as u64, true)?;
            let at = self.at(dst, src.len() as u64)?;
            self.bytes[at..at + src.len()].copy_from_slice(src);
            Ok(())
        }
    }

    struct Who(u64);
    impl ThreadOwnerResolver for Who {
        type Thread = u8;
        fn current_thread(&self) -> Option<u8> {
            Some(1)
        }
        fn is_idle(&self, _: u8) -> bool {
            false
        }
        fn process_of(&self, _: u8) -> Option<ProcessIdentity> {
            ProcessIdentity::from_kernel(self.0, 1)
        }
    }
    fn caller(pid: u64) -> TrustedCaller<u8> {
        current_caller(&Who(pid)).unwrap()
    }

    /// Runs one call through the real trap-frame adapter and returns RAX.
    fn call(rig: &mut Rig, mem: &mut Mem, pid: u64, number: u16, args: [u64; 3]) -> i64 {
        let mut registry = Registry::<8>::new();
        register(&mut registry).unwrap();
        let mut policy = SyscallPolicy::deny_all();
        for n in numbers::D6_IPC_FIRST..=numbers::D6_IPC_LAST {
            policy.allow(n).unwrap();
        }
        let mut frame = build_user_frame(0x40_0000, 0x50_0000, 0).unwrap();
        frame.rax = u64::from(number);
        [frame.rdi, frame.rsi, frame.rdx] = args;
        let mut services = D6IpcServices {
            ipc: &mut rig.ipc,
            env: Env {
                sched: &mut rig.sched,
                sync: &mut rig.sync,
            },
            memory: mem,
        };
        handle_g5_d6_ipc(&mut frame, &mut services, caller(pid), &policy, &registry);
        frame.rax as i64
    }

    fn put_message(mem: &mut Mem, payload: &[u8]) -> u64 {
        let message = crate::d6::ipc::testutil::msg(crate::d6::ipc::testutil::p(9), 7, payload);
        message.encode(&mut mem.bytes).unwrap() as u64
    }

    fn setup() -> (Rig, Mem, u64, u64) {
        let mut rig = Rig::new();
        let (a, b) = (rig.proc(1), rig.proc(2));
        let (ha, hb) = rig.pair(a, b);
        let mem = Mem {
            bytes: [0; SIZE],
            writable: true,
        };
        (rig, mem, u64::from(ha.raw()), u64::from(hb.raw()))
    }

    const OUT: u64 = BASE + 2048;
    const CAP: u64 = MAX_WIRE as u64;

    #[test]
    fn send_and_receive_between_two_processes() {
        let (mut rig, mut mem, ha, hb) = setup();
        let len = put_message(&mut mem, b"hello");
        assert_eq!(
            call(&mut rig, &mut mem, 1, numbers::D6_IPC_SEND, [ha, BASE, len]),
            1
        );
        assert_eq!(
            call(
                &mut rig,
                &mut mem,
                2,
                numbers::D6_IPC_RECEIVE,
                [hb, OUT, CAP]
            ),
            len as i64
        );
        assert_eq!(&mem.bytes[2048 + HEADER_LEN..][..5], b"hello");
        assert_eq!(
            call(
                &mut rig,
                &mut mem,
                2,
                numbers::D6_IPC_RECEIVE,
                [hb, OUT, CAP]
            ),
            Errno::Again.result()
        );
        rig.check();
    }

    #[test]
    fn a_process_cannot_use_another_processes_handle() {
        let (mut rig, mut mem, ha, _) = setup();
        rig.proc(3);
        let len = put_message(&mut mem, b"x");
        assert!(call(&mut rig, &mut mem, 3, numbers::D6_IPC_SEND, [ha, BASE, len]) < 0);
        assert!(call(&mut rig, &mut mem, 3, numbers::D6_IPC_CLOSE, [ha, 0, 0]) < 0);
        assert_eq!(rig.ipc.stats().sent, 0);
        rig.check();
    }

    #[test]
    fn bad_buffers_fail_without_consuming_the_message() {
        let (mut rig, mut mem, ha, hb) = setup();
        let len = put_message(&mut mem, b"keep");
        call(&mut rig, &mut mem, 1, numbers::D6_IPC_SEND, [ha, BASE, len]);
        let kernel = 0xffff_8000_0000_0000;
        for (address, capacity, expected) in [
            (0, CAP, Errno::Fault),
            (kernel, CAP, Errno::Fault),
            (u64::MAX - 4, CAP, Errno::Fault),
            (OUT, CAP - 1, Errno::Invalid),
        ] {
            assert_eq!(
                call(
                    &mut rig,
                    &mut mem,
                    2,
                    numbers::D6_IPC_RECEIVE,
                    [hb, address, capacity]
                ),
                expected.result()
            );
        }
        mem.writable = false;
        assert_eq!(
            call(
                &mut rig,
                &mut mem,
                2,
                numbers::D6_IPC_RECEIVE,
                [hb, OUT, CAP]
            ),
            Errno::Fault.result()
        );
        assert_eq!(rig.ipc.stats().received, 0);
        mem.writable = true;
        assert_eq!(
            call(
                &mut rig,
                &mut mem,
                2,
                numbers::D6_IPC_RECEIVE,
                [hb, OUT, CAP]
            ),
            len as i64
        );
        rig.check();
    }

    #[test]
    fn send_rejects_hostile_lengths_and_pointers() {
        let (mut rig, mut mem, ha, _) = setup();
        for (address, len) in [
            (BASE, 0),
            (BASE, MAX_WIRE as u64 + 1),
            (BASE, u64::MAX),
            (0, HEADER_LEN as u64),
            (u64::MAX - 1, HEADER_LEN as u64),
        ] {
            assert!(
                call(
                    &mut rig,
                    &mut mem,
                    1,
                    numbers::D6_IPC_SEND,
                    [ha, address, len]
                ) < 0
            );
        }
        assert_eq!(
            call(
                &mut rig,
                &mut mem,
                1,
                numbers::D6_IPC_SEND,
                [1 << 40, BASE, 16]
            ),
            Errno::BadHandle.result()
        );
        assert_eq!(rig.ipc.stats().sent, 0);
        rig.check();
    }

    #[test]
    fn closed_handle_is_dead_and_unimplemented_calls_are_rejected() {
        let (mut rig, mut mem, ha, hb) = setup();
        assert_eq!(
            call(&mut rig, &mut mem, 1, numbers::D6_IPC_CLOSE, [ha, 0, 0]),
            0
        );
        assert_eq!(
            call(&mut rig, &mut mem, 1, numbers::D6_IPC_CLOSE, [ha, 0, 0]),
            Errno::BadHandle.result()
        );
        assert_eq!(
            call(
                &mut rig,
                &mut mem,
                2,
                numbers::D6_IPC_RECEIVE,
                [hb, OUT, CAP]
            ),
            Errno::Io.result()
        );
        for number in [
            numbers::D6_IPC_SEND_HANDLE,
            numbers::D6_IPC_RECEIVE_TIMED,
            numbers::D6_IPC_SEND_GRANT,
            numbers::D6_IPC_RECEIVE_GRANT,
        ] {
            assert_eq!(
                call(&mut rig, &mut mem, 2, number, [hb, 0, 0]),
                Errno::NotSupported.result()
            );
        }
        rig.check();
    }

    #[test]
    fn a_capability_moves_to_the_receiver_only_through_the_message() {
        let mut rig = Rig::new();
        let (a, b) = (rig.proc(1), rig.proc(2));
        let (ha, hb) = rig.pair(a, b);
        let (extra, _) = rig.pair(a, a);
        let mut mem = Mem {
            bytes: [0; SIZE],
            writable: true,
        };
        let request = crate::d6::ipc_message::TransferRequest {
            handle: extra.raw(),
            rights: crate::d6::capability::Rights::SEND,
        };
        let len = crate::d6::ipc::testutil::msg(a, 1, b"cap")
            .with_transfers(&[request])
            .unwrap()
            .encode(&mut mem.bytes)
            .unwrap() as u64;
        let (ha, hb) = (u64::from(ha.raw()), u64::from(hb.raw()));
        assert!(call(&mut rig, &mut mem, 1, numbers::D6_IPC_SEND, [ha, BASE, len]) > 0);
        assert_eq!(
            call(
                &mut rig,
                &mut mem,
                2,
                numbers::D6_IPC_RECEIVE,
                [hb, OUT, CAP]
            ),
            len as i64
        );
        let at = 2048 + HEADER_LEN;
        let received = u32::from_le_bytes(mem.bytes[at..at + 4].try_into().unwrap());
        assert_eq!(
            rig.ipc.rights_of(b, Handle::from_raw(received)).unwrap(),
            crate::d6::capability::Rights::SEND
        );
        rig.check();
    }
}

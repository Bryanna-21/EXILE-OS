//! Routing adapter that preserves the established D5 and B3 syscall implementations.
use crate::g5::{
    abi::RegisterArgs, arguments::SyscallArgs as G5Args, dispatch, errors::Errno,
    policy::SyscallPolicy, service::KernelServices, syscall_registry::Registry,
};
use crate::{
    frame::TrapFrame,
    usermode::{FrameDisposition, SyscallHost, SyscallOutcome, UserMemory},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    ExistingD5,
    ExistingB3Ipc,
    G5D6Ipc,
    G5Core,
    ExistingExtension,
    Reject,
}

/// Resolve only syscall numbers with an actual owner.
///
/// D5 and B3 retain their existing implementations. G5 core and extension
/// numbers are routable only after a handler has been registered. Unknown
/// numbers never fall through to an imaginary extension handler.
pub fn route<const N: usize>(
    number: u16,
    policy: &SyscallPolicy,
    registry: &Registry<N>,
) -> Result<Route, Errno> {
    if number > crate::g5::numbers::MAX || crate::g5::numbers::is_reserved(number) {
        return Ok(Route::Reject);
    }

    if !policy.permits(number) {
        return Err(Errno::Permission);
    }

    if crate::g5::numbers::is_d5(number) {
        return Ok(Route::ExistingD5);
    }

    if crate::g5::numbers::is_b3_ipc(number) {
        return Ok(Route::ExistingB3Ipc);
    }

    if crate::g5::numbers::is_d6_ipc(number) {
        return Ok(if registry.lookup(number).is_some() {
            Route::G5D6Ipc
        } else {
            Route::Reject
        });
    }

    if crate::g5::numbers::is_defined_core(number) {
        return Ok(if registry.lookup(number).is_some() {
            Route::G5Core
        } else {
            Route::Reject
        });
    }

    if number >= crate::g5::numbers::EXTENSION_FIRST {
        return Ok(if registry.lookup(number).is_some() {
            Route::ExistingExtension
        } else {
            Route::Reject
        });
    }

    Ok(Route::Reject)
}

/// Policy-gated adapter for D5's established 0..=4 syscall path.
/// B3 IPC calls remain owned by `b3::syscall_dispatch`.
pub fn handle_d5<H: SyscallHost, M: UserMemory>(
    frame: &mut TrapFrame,
    host: &mut H,
    mem: &M,
    policy: &SyscallPolicy,
) -> FrameDisposition {
    let number = match u16::try_from(frame.rax) {
        Ok(number) => number,
        Err(_) => {
            return crate::usermode::apply_outcome(
                frame,
                SyscallOutcome::Return(Errno::NotSupported.result()),
            );
        }
    };

    if !crate::g5::numbers::is_d5(number) {
        return crate::usermode::apply_outcome(
            frame,
            SyscallOutcome::Return(Errno::NotSupported.result()),
        );
    }

    if !policy.permits(number) {
        return crate::usermode::apply_outcome(
            frame,
            SyscallOutcome::Return(Errno::Permission.result()),
        );
    }

    crate::usermode::handle_syscall(frame, host, mem)
}

/// Executes a registered G5 core call after the process policy gate.
pub fn handle_g5_core<const N: usize>(
    frame: &mut TrapFrame,
    services: &mut dyn KernelServices,
    caller: crate::g5::owner_context::TrustedCaller<crate::thread::Handle>,
    policy: &SyscallPolicy,
    registry: &Registry<N>,
) -> FrameDisposition {
    let number = match u16::try_from(frame.rax) {
        Ok(number) => number,
        Err(_) => {
            return crate::usermode::apply_outcome(
                frame,
                SyscallOutcome::Return(Errno::NotSupported.result()),
            );
        }
    };

    match route(number, policy, registry) {
        Ok(Route::G5Core) => {}
        Ok(_) => {
            return crate::usermode::apply_outcome(
                frame,
                SyscallOutcome::Return(Errno::NotSupported.result()),
            );
        }
        Err(error) => {
            return crate::usermode::apply_outcome(frame, SyscallOutcome::Return(error.result()));
        }
    }

    let raw = RegisterArgs::new(
        frame.rax,
        [
            frame.rdi, frame.rsi, frame.rdx, frame.r10, frame.r8, frame.r9,
        ],
    );

    let result = match G5Args::try_from(raw) {
        Ok(args) => match dispatch::dispatch(
            services,
            &crate::g5::security_context::SecurityContext::from_trusted_caller(caller, *policy),
            &args,
            registry,
        ) {
            Ok(value) if value <= i64::MAX as u64 => value as i64,
            Ok(_) => Errno::Invalid.result(),
            Err(error) => error.result(),
        },
        Err(error) => error.result(),
    };

    crate::usermode::apply_outcome(frame, SyscallOutcome::Return(result))
}


/// Executes a registered D6 IPC call through the same trusted G5 policy and handler registry.
///
/// The caller identity must come from the scheduler/process-table resolver. This adapter only
/// accepts the reserved D6 range; legacy B3 calls remain owned by the B3 dispatcher.
pub fn handle_g5_d6_ipc<const N: usize, T: Copy>(
    frame: &mut TrapFrame,
    services: &mut dyn KernelServices,
    caller: crate::g5::owner_context::TrustedCaller<T>,
    policy: &SyscallPolicy,
    registry: &Registry<N>,
) -> FrameDisposition {
    let number = match u16::try_from(frame.rax) {
        Ok(number) => number,
        Err(_) => {
            return crate::usermode::apply_outcome(
                frame,
                SyscallOutcome::Return(Errno::NotSupported.result()),
            );
        }
    };

    match route(number, policy, registry) {
        Ok(Route::G5D6Ipc) => {}
        Ok(_) => {
            return crate::usermode::apply_outcome(
                frame,
                SyscallOutcome::Return(Errno::NotSupported.result()),
            );
        }
        Err(error) => {
            return crate::usermode::apply_outcome(frame, SyscallOutcome::Return(error.result()));
        }
    }

    let raw = RegisterArgs::new(
        frame.rax,
        [
            frame.rdi, frame.rsi, frame.rdx, frame.r10, frame.r8, frame.r9,
        ],
    );

    let result = match G5Args::try_from(raw) {
        Ok(args) => match dispatch::dispatch(
            services,
            &crate::g5::security_context::SecurityContext::from_trusted_caller(caller, *policy),
            &args,
            registry,
        ) {
            Ok(value) if value <= i64::MAX as u64 => value as i64,
            Ok(_) => Errno::Invalid.result(),
            Err(error) => error.result(),
        },
        Err(error) => error.result(),
    };

    crate::usermode::apply_outcome(frame, SyscallOutcome::Return(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::g5::{
        arguments::SyscallArgs, errors::Errno, numbers, process_identity::ProcessIdentity,
        service::KernelServices, syscall_registry::Registry,
    };

    fn stub_handler(
        _services: &mut dyn KernelServices,
        _identity: ProcessIdentity,
        _args: &SyscallArgs,
    ) -> Result<u64, Errno> {
        Ok(0)
    }

    fn permitted_policy(numbers_to_allow: &[u16]) -> SyscallPolicy {
        let mut policy = SyscallPolicy::deny_all();
        for number in numbers_to_allow {
            policy.allow(*number).unwrap();
        }
        policy
    }

    #[test]
    fn unregistered_core_and_extension_numbers_are_rejected() {
        let policy = permitted_policy(&[numbers::SYS_CLOCK_GET, numbers::EXTENSION_FIRST]);
        let registry = Registry::<4>::new();

        assert_eq!(
            route(numbers::SYS_CLOCK_GET, &policy, &registry),
            Ok(Route::Reject)
        );
        assert_eq!(
            route(numbers::EXTENSION_FIRST, &policy, &registry),
            Ok(Route::Reject)
        );
    }

    #[test]
    fn registered_core_and_extension_numbers_are_routable() {
        let policy = permitted_policy(&[numbers::SYS_CLOCK_GET, numbers::EXTENSION_FIRST]);
        let mut registry = Registry::<4>::new();
        registry
            .register(numbers::SYS_CLOCK_GET, stub_handler)
            .unwrap();
        registry
            .register(numbers::EXTENSION_FIRST, stub_handler)
            .unwrap();

        assert_eq!(
            route(numbers::SYS_CLOCK_GET, &policy, &registry),
            Ok(Route::G5Core)
        );
        assert_eq!(
            route(numbers::EXTENSION_FIRST, &policy, &registry),
            Ok(Route::ExistingExtension)
        );
    }

    #[test]
    fn registered_d6_ipc_handlers_route_without_claiming_legacy_b3() {
        let policy = permitted_policy(&[numbers::D6_IPC_SEND, numbers::B3_IPC_FIRST]);
        let mut registry = Registry::<2>::new();
        registry
            .register(numbers::D6_IPC_SEND, stub_handler)
            .unwrap();

        assert_eq!(
            route(numbers::D6_IPC_SEND, &policy, &registry),
            Ok(Route::G5D6Ipc)
        );
        assert_eq!(
            route(numbers::B3_IPC_FIRST, &policy, &registry),
            Ok(Route::ExistingB3Ipc)
        );
        assert_eq!(
            registry.register(numbers::B3_IPC_FIRST, stub_handler),
            Err(Errno::Invalid)
        );
    }

    #[test]
    fn established_d5_and_ipc_ranges_keep_their_owners() {
        let policy = permitted_policy(&[numbers::SYS_GETPID, numbers::B3_IPC_FIRST]);
        let registry = Registry::<1>::new();

        assert_eq!(
            route(numbers::SYS_GETPID, &policy, &registry),
            Ok(Route::ExistingD5)
        );
        assert_eq!(
            route(numbers::B3_IPC_FIRST, &policy, &registry),
            Ok(Route::ExistingB3Ipc)
        );
        assert_eq!(
            route(numbers::D6_IPC_FIRST, &policy, &registry),
            Ok(Route::Reject)
        );
    }

    struct ExtensionTestServices {
        clock_calls: usize,
    }

    impl KernelServices for ExtensionTestServices {
        fn process_id(&mut self, _: ProcessIdentity) -> Result<u64, Errno> {
            Err(Errno::NotSupported)
        }

        fn exit_process(&mut self, _: ProcessIdentity, _: i32) -> Result<(), Errno> {
            Err(Errno::NotSupported)
        }

        fn yield_current(&mut self, _: ProcessIdentity) -> Result<(), Errno> {
            Err(Errno::NotSupported)
        }

        fn monotonic_time(&mut self, _: ProcessIdentity) -> Result<u64, Errno> {
            self.clock_calls += 1;
            Ok(0x1234)
        }

        fn close_handle(&mut self, _: ProcessIdentity, _: u32) -> Result<(), Errno> {
            Err(Errno::NotSupported)
        }

        fn memory_query(&mut self, _: ProcessIdentity, _: u64) -> Result<u64, Errno> {
            Err(Errno::NotSupported)
        }
    }

    struct ExtensionTestResolver(ProcessIdentity);

    impl crate::g5::owner_context::ThreadOwnerResolver for ExtensionTestResolver {
        type Thread = u8;

        fn current_thread(&self) -> Option<Self::Thread> {
            Some(7)
        }

        fn is_idle(&self, _: Self::Thread) -> bool {
            false
        }

        fn process_of(&self, _: Self::Thread) -> Option<ProcessIdentity> {
            Some(self.0)
        }
    }

    fn extension_test_handler(
        services: &mut dyn KernelServices,
        caller: ProcessIdentity,
        _: &SyscallArgs,
    ) -> Result<u64, Errno> {
        services.monotonic_time(caller)
    }

    #[test]
    fn registered_extension_dispatch_executes_its_handler() {
        let identity = ProcessIdentity::from_kernel(77, 3).unwrap();
        let caller =
            crate::g5::owner_context::current_caller(&ExtensionTestResolver(identity)).unwrap();

        let mut policy = SyscallPolicy::deny_all();
        policy.allow(numbers::EXTENSION_FIRST).unwrap();

        let context =
            crate::g5::security_context::SecurityContext::from_trusted_caller(caller, policy);

        let mut registry = Registry::<2>::new();
        registry
            .register(numbers::EXTENSION_FIRST, extension_test_handler)
            .unwrap();

        let args = SyscallArgs {
            number: numbers::EXTENSION_FIRST,
            values: [0; 6],
        };

        let mut services = ExtensionTestServices { clock_calls: 0 };

        let result = crate::g5::dispatch::dispatch(&mut services, &context, &args, &registry);

        assert_eq!(result, Ok(0x1234));
        assert_eq!(services.clock_calls, 1);
    }

    #[test]
    fn registered_d6_ipc_dispatch_uses_trusted_identity_and_policy() {
        use crate::usermode::{build_user_frame, FrameDisposition, ReturnPath};

        let identity = ProcessIdentity::from_kernel(88, 4).unwrap();
        let caller =
            crate::g5::owner_context::current_caller(&ExtensionTestResolver(identity)).unwrap();
        let mut policy = SyscallPolicy::deny_all();
        policy.allow(numbers::D6_IPC_SEND).unwrap();

        let mut registry = Registry::<2>::new();
        registry
            .register(numbers::D6_IPC_SEND, extension_test_handler)
            .unwrap();

        let mut frame = build_user_frame(0x1000, 0x8000, 0).unwrap();
        frame.rax = numbers::D6_IPC_SEND as u64;
        let mut services = ExtensionTestServices { clock_calls: 0 };

        assert_eq!(
            handle_g5_d6_ipc(
                &mut frame,
                &mut services,
                caller,
                &policy,
                &registry,
            ),
            FrameDisposition::Return(ReturnPath::Sysret)
        );
        assert_eq!(frame.rax, 0x1234);
        assert_eq!(services.clock_calls, 1);
    }

    #[test]
    fn d6_ipc_dispatch_rejects_denied_and_unregistered_calls() {
        use crate::usermode::{build_user_frame, FrameDisposition, ReturnPath};

        let identity = ProcessIdentity::from_kernel(89, 5).unwrap();
        let caller =
            crate::g5::owner_context::current_caller(&ExtensionTestResolver(identity)).unwrap();
        let registry = Registry::<1>::new();
        let mut services = ExtensionTestServices { clock_calls: 0 };

        let mut denied = build_user_frame(0x1000, 0x8000, 0).unwrap();
        denied.rax = numbers::D6_IPC_SEND as u64;
        assert_eq!(
            handle_g5_d6_ipc(
                &mut denied,
                &mut services,
                caller,
                &SyscallPolicy::deny_all(),
                &registry,
            ),
            FrameDisposition::Return(ReturnPath::Sysret)
        );
        assert_eq!(denied.rax as i64, Errno::Permission.result());
        assert_eq!(services.clock_calls, 0);

        let mut unregistered = build_user_frame(0x1000, 0x8000, 0).unwrap();
        unregistered.rax = numbers::D6_IPC_SEND as u64;
        let mut policy = SyscallPolicy::deny_all();
        policy.allow(numbers::D6_IPC_SEND).unwrap();
        assert_eq!(
            handle_g5_d6_ipc(
                &mut unregistered,
                &mut services,
                caller,
                &policy,
                &registry,
            ),
            FrameDisposition::Return(ReturnPath::Sysret)
        );
        assert_eq!(unregistered.rax as i64, Errno::NotSupported.result());
        assert_eq!(services.clock_calls, 0);
    }

    #[test]
    fn denied_reserved_and_unassigned_numbers_never_route() {
        let policy = permitted_policy(&[numbers::SYS_CLOCK_GET, numbers::RESERVED_FIRST, 9, 15]);
        let registry = Registry::<2>::new();

        assert_eq!(
            route(
                numbers::SYS_CLOCK_GET,
                &SyscallPolicy::deny_all(),
                &registry
            ),
            Err(Errno::Permission)
        );
        assert_eq!(
            route(numbers::RESERVED_FIRST, &policy, &registry),
            Ok(Route::Reject)
        );
        assert_eq!(route(9, &policy, &registry), Ok(Route::Reject));
        assert_eq!(route(15, &policy, &registry), Ok(Route::Reject));
        assert_eq!(
            route(numbers::MAX + 1, &policy, &registry),
            Ok(Route::Reject)
        );
    }
}

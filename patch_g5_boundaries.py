from pathlib import Path

ROOT = Path("ExileKernel/src/g5")
changed = []

def write(name, content):
    p = ROOT / name
    p.write_text(content, encoding="utf-8")
    changed.append(str(p))

def replace_once(name, old, new):
    p = ROOT / name
    content = p.read_text(encoding="utf-8")
    count = content.count(old)
    if count != 1:
        raise SystemExit(f"STOP: {name}: expected one exact match, found {count}")
    p.write_text(content.replace(old, new, 1), encoding="utf-8")
    changed.append(str(p))

# 1. SecurityContext can only be created from a kernel-resolved caller.
write("security_context.rs", """//! Immutable identity + mutable policy bundle passed to the G5 dispatcher.
use crate::g5::{
    owner_context::TrustedCaller,
    policy::SyscallPolicy,
    process_identity::ProcessIdentity,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecurityContext {
    identity: ProcessIdentity,
    policy: SyscallPolicy,
}

impl SecurityContext {
    /// Build a context only from a caller resolved by the kernel's D5 ownership adapter.
    ///
    /// This is crate-private: syscall entry code must not accept a raw process identity
    /// supplied by an untrusted caller.
    pub(crate) const fn from_trusted_caller<T: Copy>(
        caller: TrustedCaller<T>,
        policy: SyscallPolicy,
    ) -> Self {
        Self {
            identity: caller.identity(),
            policy,
        }
    }

    pub const fn identity(&self) -> ProcessIdentity {
        self.identity
    }

    pub const fn policy(&self) -> &SyscallPolicy {
        &self.policy
    }

    pub fn policy_mut_before_seal(
        &mut self,
    ) -> Result<&mut SyscallPolicy, crate::g5::errors::Errno> {
        if self.policy.is_sealed() {
            Err(crate::g5::errors::Errno::Permission)
        } else {
            Ok(&mut self.policy)
        }
    }

    pub fn seal(&mut self) {
        self.policy.seal();
    }
}
""")

# 2. Restrict trusted caller construction to crate-controlled kernel code.
write("owner_context.rs", """//! Kernel-only thread-to-process binding.
//!
//! A caller identity is derived from the current scheduler thread and the live D5
//! process table. It is never accepted from syscall registers or user memory.
use crate::g5::process_identity::ProcessIdentity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerError {
    NoCurrentThread,
    NoLiveProcess,
    IdleThread,
}

pub(crate) trait ThreadOwnerResolver {
    type Thread: Copy;

    fn current_thread(&self) -> Option<Self::Thread>;
    fn is_idle(&self, thread: Self::Thread) -> bool;
    fn process_of(&self, thread: Self::Thread) -> Option<ProcessIdentity>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustedCaller<T: Copy> {
    thread: T,
    identity: ProcessIdentity,
}

impl<T: Copy> TrustedCaller<T> {
    pub const fn thread(self) -> T {
        self.thread
    }

    pub const fn identity(self) -> ProcessIdentity {
        self.identity
    }
}

/// Resolve the current thread into a trusted, generation-bound caller identity.
///
/// Kept crate-private so external callers cannot provide a fabricated resolver.
pub(crate) fn current_caller<R: ThreadOwnerResolver>(
    resolver: &R,
) -> Result<TrustedCaller<R::Thread>, OwnerError> {
    let thread = resolver
        .current_thread()
        .ok_or(OwnerError::NoCurrentThread)?;

    if resolver.is_idle(thread) {
        return Err(OwnerError::IdleThread);
    }

    let identity = resolver
        .process_of(thread)
        .ok_or(OwnerError::NoLiveProcess)?;

    Ok(TrustedCaller { thread, identity })
}
""")

# 3. Remove the raw identity dispatch entry point entirely.
write("dispatch.rs", """//! Default-deny policy + validated-number dispatch.
use crate::g5::{
    arguments::SyscallArgs,
    errors::Errno,
    security_context::SecurityContext,
    service::KernelServices,
    syscall_registry::Registry,
};

pub fn dispatch<const N: usize>(
    services: &mut dyn KernelServices,
    context: &SecurityContext,
    args: &SyscallArgs,
    registry: &Registry<N>,
) -> Result<u64, Errno> {
    if args.number > crate::g5::numbers::MAX
        || crate::g5::numbers::is_reserved(args.number)
    {
        return Err(Errno::NotSupported);
    }

    if !context.policy().permits(args.number) {
        return Err(Errno::Permission);
    }

    let handler = registry.lookup(args.number).ok_or(Errno::NotSupported)?;
    handler(services, context.identity(), args)
}

/// Same policy path with bounded audit recording for denied or failed calls.
pub fn dispatch_audited<const N: usize>(
    services: &mut dyn KernelServices,
    context: &SecurityContext,
    args: &SyscallArgs,
    registry: &Registry<N>,
    audit: &mut crate::g5::audit::AuditRing<64>,
) -> Result<u64, Errno> {
    let result = dispatch(services, context, args, registry);

    if let Err(error) = result {
        let kind = if error == Errno::Permission {
            crate::g5::audit::EventKind::SyscallDenied
        } else {
            crate::g5::audit::EventKind::SyscallFailed
        };
        audit.record(context.identity().pid(), kind, args.number);
    }

    result
}
""")

# 4. Remove caller-supplied teardown Boolean and document deliberate retention.
p = ROOT / "process_policy_table.rs"
content = p.read_text(encoding="utf-8")
start = content.find("    /// Removal is allowed only after the D5 process lifecycle")
end_marker = "\n}\n\nimpl<const N: usize> Default"
end = content.find(end_marker, start)
if start < 0 or end < 0:
    raise SystemExit("STOP: could not locate exact policy-removal method block")
content = content[:start] + content[end:]
content = content.replace(
    "//! Fixed-capacity per-process syscall policy registry, keyed by D5-derived identity.",
    """//! Fixed-capacity per-process syscall policy registry, keyed by D5-derived identity.
//!
//! Policy records are intentionally retained: this module has no trusted combined
//! D5+B3 teardown completion proof. Do not add removal based on a caller-supplied
//! Boolean or on D5 state alone. Until unified lifecycle integration exists, records
//! consume capacity rather than risk reusing policy state for a live process."""
)
content = content.replace(
    "    #[test]\n    fn teardown_gate_controls_removal() {\n"
    "        let id = identity(42, 1);\n"
    "        let mut table = ProcessPolicyTable::<1>::new();\n\n"
    "        table.insert(id).unwrap();\n"
    "        assert_eq!(table.remove_after_teardown(id, false), Err(Errno::Busy));\n\n"
    "        table.remove_after_teardown(id, true).unwrap();\n"
    "        assert_eq!(table.policy(id), Err(Errno::NoEntry));\n"
    "    }\n",
    ""
)
p.write_text(content, encoding="utf-8")
changed.append(str(p))

# 5. Change the G5 core integration API to require TrustedCaller.
p = ROOT / "integration.rs"
content = p.read_text(encoding="utf-8")
old = "    process_identity::ProcessIdentity,\n"
if content.count(old) != 1:
    raise SystemExit("STOP: integration.rs ProcessIdentity import differs")
content = content.replace(old, "", 1)

old = """    identity: ProcessIdentity,
    policy: &SyscallPolicy,
    registry: &Registry<N>,
) -> FrameDisposition {"""
new = """    caller: crate::g5::owner_context::TrustedCaller<crate::thread::Handle>,
    policy: &SyscallPolicy,
    registry: &Registry<N>,
) -> FrameDisposition {"""
if content.count(old) != 1:
    raise SystemExit("STOP: handle_g5_core signature differs")
content = content.replace(old, new, 1)

old = """            &crate::g5::security_context::SecurityContext::new(identity, *policy),"""
new = """            &crate::g5::security_context::SecurityContext::from_trusted_caller(
                caller,
                *policy,
            ),"""
if content.count(old) != 1:
    raise SystemExit("STOP: SecurityContext construction call differs")
content = content.replace(old, new, 1)

# Existing tests need ProcessIdentity for the handler function signature.
old = """        numbers,
        service::KernelServices,"""
new = """        numbers,
        process_identity::ProcessIdentity,
        service::KernelServices,"""
if content.count(old) != 1:
    raise SystemExit("STOP: integration test import block differs")
content = content.replace(old, new, 1)

# Add a real handler-execution regression test before the test module's final brace.
marker = """    #[test]
    fn denied_reserved_and_unassigned_numbers_never_route()"""
if content.count(marker) != 1:
    raise SystemExit("STOP: could not locate integration test insertion point")

test = r'''
    struct TestServices {
        clock_calls: usize,
    }

    impl KernelServices for TestServices {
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

    struct TestResolver(ProcessIdentity);

    impl crate::g5::owner_context::ThreadOwnerResolver for TestResolver {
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

    fn extension_handler(
        services: &mut dyn KernelServices,
        caller: ProcessIdentity,
        _: &SyscallArgs,
    ) -> Result<u64, Errno> {
        services.monotonic_time(caller)
    }

    #[test]
    fn registered_extension_dispatch_executes_its_handler() {
        let identity = ProcessIdentity::from_kernel(77, 3).unwrap();
        let caller = crate::g5::owner_context::current_caller(&TestResolver(identity))
            .expect("test resolver supplies a live non-idle caller");

        let mut policy = SyscallPolicy::deny_all();
        policy.allow(numbers::EXTENSION_FIRST).unwrap();
        let context = crate::g5::security_context::SecurityContext::from_trusted_caller(
            caller,
            policy,
        );

        let mut registry = Registry::<2>::new();
        registry
            .register(numbers::EXTENSION_FIRST, extension_handler)
            .unwrap();

        let args = SyscallArgs::try_from(RegisterArgs::new(
            numbers::EXTENSION_FIRST as u64,
            [0; 6],
        ))
        .unwrap();

        let mut services = TestServices { clock_calls: 0 };
        let result = crate::g5::dispatch::dispatch(
            &mut services,
            &context,
            &args,
            &registry,
        );

        assert_eq!(result, Ok(0x1234));
        assert_eq!(services.clock_calls, 1, "registered handler must execute exactly once");
    }

'''
content = content.replace(marker, test + marker, 1)
p.write_text(content, encoding="utf-8")
changed.append(str(p))

# 6. Document that KernelServices is an interface, not a production backend.
replace_once(
    "service.rs",
    "//! Small kernel-service contract exposed to the syscall dispatcher.",
    """//! Small kernel-service contract exposed to the syscall dispatcher.
//!
//! This is currently an interface/host-test seam, not a production kernel backend.
//! No production implementation is wired into Kernel, Cluster, D5, or B3 yet.
//! Do not claim that G5 syscalls are live until a real implementation is connected
//! to the existing process, scheduler, handle, and address-space owners."""
)

# 7. Make the existing single-CPU limitation explicit at hook storage and installation.
p = Path("ExileKernel/src/d5/usermode.rs")
content = p.read_text(encoding="utf-8")
old = """    static HANDLER: AtomicUsize = AtomicUsize::new(0);
    static FAILURE: AtomicUsize = AtomicUsize::new(0);

    /// Installs the syscall handler (it fills `frame.rax`, or terminates via the scheduler) and
    /// the function that terminates the process when a return frame is invalid."""
new = """    // SINGLE-CPU ONLY: these hooks are global, not per-CPU. The syscall entry path
    // has no per-CPU handler lookup or synchronization with CPU-local process state.
    // Do not enable this hook path on SMP until the handler/failure pair is moved into
    // a real per-CPU structure and initialized on every participating CPU.
    static HANDLER: AtomicUsize = AtomicUsize::new(0);
    static FAILURE: AtomicUsize = AtomicUsize::new(0);

    /// Installs the global syscall handler and invalid-return failure hook.
    ///
    /// # SMP limitation
    /// This API is single-CPU only. Atomic pointer publication does not make the
    /// handler's scheduler, process table, or execution context safe across CPUs."""
if content.count(old) != 1:
    raise SystemExit("STOP: syscall hook block differs")
p.write_text(content.replace(old, new, 1), encoding="utf-8")
changed.append(str(p))

print("G5 boundary patch applied:")
for item in changed:
    print("  " + item)

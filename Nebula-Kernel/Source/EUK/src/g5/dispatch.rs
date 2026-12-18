//! Default-deny policy + validated-number dispatch.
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

//! Service capability provisioning over the authoritative D6 object/capability tables.
use crate::d6::{
    capability::Rights,
    handle::Handle,
    ipc::Ipc,
    object::{Error as D6Error, ObjectId, Owner},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityError {
    InvalidRights,
    Capacity,
    RollbackFailed,
    D6(D6Error),
}
impl From<D6Error> for CapabilityError {
    fn from(error: D6Error) -> Self {
        Self::D6(error)
    }
}

/// Grants a service only a kernel-authorized subset of a resource's delegable rights.
/// The capability is minted by D6 and installed in the service's own handle table; no
/// global or ambient resource authority is created.
pub fn grant_service_capability(
    ipc: &mut Ipc,
    resource: ObjectId,
    service: Owner,
    rights: Rights,
    delegable: Rights,
) -> Result<Handle, CapabilityError> {
    if !service.is_process()
        || rights.is_empty()
        || rights == Rights::ALL
        || !rights.is_subset_of(delegable)
    {
        return Err(CapabilityError::InvalidRights);
    }
    ipc.procs
        .get_mut(service)?
        .grant(&mut ipc.caps, &mut ipc.objects, resource, rights)
        .map_err(CapabilityError::D6)
}

/// Revokes every capability derived from the service handle, then closes the root handle.
/// D6 validates ownership and REVOKE authority; stale or foreign handles are rejected.
pub fn revoke_service_capability(
    ipc: &mut Ipc,
    service: Owner,
    handle: Handle,
) -> Result<usize, CapabilityError> {
    // Kernel-owned revocation does not require granting REVOKE to the service itself.
    let cap = ipc.procs.get_mut(service)?.detach(handle)?;
    Ok(ipc.caps.revoke_subtree(&mut ipc.objects, cap)?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceCapabilitySpec {
    pub resource: ObjectId,
    pub rights: Rights,
    /// The kernel-owned resource policy's delegable rights, never supplied by the service.
    pub delegable: Rights,
}

pub struct ServiceCapabilitySet<const N: usize> {
    handles: [Option<Handle>; N],
    len: usize,
}
impl<const N: usize> ServiceCapabilitySet<N> {
    pub const fn new() -> Self {
        Self {
            handles: [None; N],
            len: 0,
        }
    }
    pub const fn len(&self) -> usize {
        self.len
    }
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn get(&self, index: usize) -> Option<Handle> {
        if index >= self.len {
            None
        } else {
            self.handles[index]
        }
    }
}

/// Installs a complete, bounded capability plan. If any grant fails, every capability already
/// installed by this transaction is revoked before the error is returned.
pub fn grant_service_capabilities<const N: usize>(
    ipc: &mut Ipc,
    service: Owner,
    specs: &[ServiceCapabilitySpec],
) -> Result<ServiceCapabilitySet<N>, CapabilityError> {
    if specs.len() > N {
        return Err(CapabilityError::Capacity);
    }
    let mut granted = ServiceCapabilitySet::<N>::new();
    for spec in specs {
        match grant_service_capability(ipc, spec.resource, service, spec.rights, spec.delegable) {
            Ok(handle) => {
                granted.handles[granted.len] = Some(handle);
                granted.len += 1;
            }
            Err(error) => {
                let mut rollback_failed = false;
                for handle in granted.handles[..granted.len].iter().flatten().copied() {
                    if revoke_service_capability(ipc, service, handle).is_err() {
                        rollback_failed = true;
                    }
                }
                return Err(if rollback_failed {
                    CapabilityError::RollbackFailed
                } else {
                    error
                });
            }
        }
    }
    Ok(granted)
}

/// Revokes a previously committed startup grant set. All entries are attempted; a failure is
/// surfaced rather than silently leaving service authority behind.
pub fn revoke_service_capabilities<const N: usize>(
    ipc: &mut Ipc,
    service: Owner,
    mut grants: ServiceCapabilitySet<N>,
) -> Result<usize, CapabilityError> {
    let mut revoked = 0usize;
    let mut failure = None;
    let len = grants.len;
    for handle in grants.handles[..len].iter_mut().filter_map(Option::take) {
        match revoke_service_capability(ipc, service, handle) {
            Ok(count) => revoked = revoked.saturating_add(count),
            Err(error) => failure = Some(error),
        }
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(revoked),
    }
}

//! Bounded, capability-backed service directory and connection broker.
//!
//! The directory is kernel-owned metadata. A registered service owns its listener capability;
//! each successful connect creates a fresh channel pair, moves the server end into the service's
//! capability table, and queues that handle for accept. Client connections are never shared.

use crate::caps::{Handle, ObjectType, Rights};
use crate::ipc::{IpcScheduler, State};
use crate::status;
use omni_kernel7::sched::{Sched, SpaceId};

pub const MAX_SERVICES: usize = 8;
pub const MAX_SERVICE_NAME: usize = 32;
pub const MAX_PENDING_CONNECTIONS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct ServiceName {
    bytes: [u8; MAX_SERVICE_NAME],
    len: u8,
}

impl ServiceName {
    fn parse(input: &[u8]) -> Result<Self, i64> {
        if input.is_empty() || input.len() > MAX_SERVICE_NAME {
            return Err(status::INVALID_ARGUMENT);
        }
        let mut bytes = [0; MAX_SERVICE_NAME];
        for (i, byte) in input.iter().copied().enumerate() {
            if !byte.is_ascii_lowercase()
                && !byte.is_ascii_digit()
                && !matches!(byte, b'.' | b'_' | b'-')
            {
                return Err(status::INVALID_ARGUMENT);
            }
            bytes[i] = byte;
        }
        Ok(Self {
            bytes,
            len: input.len() as u8,
        })
    }
}

#[derive(Clone, Copy)]
struct Service {
    name: ServiceName,
    owner: SpaceId,
    listener: Handle,
    pending: [Handle; MAX_PENDING_CONNECTIONS],
    head: usize,
    len: usize,
}

const EMPTY_SERVICE: Option<Service> = None;

/// Fixed-capacity service directory. It allocates no memory and is suitable for `no_std`.
pub struct ServiceDirectory {
    entries: [Option<Service>; MAX_SERVICES],
}

impl ServiceDirectory {
    pub const fn new() -> Self {
        Self {
            entries: [EMPTY_SERVICE; MAX_SERVICES],
        }
    }

    fn find(&self, name: ServiceName) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.is_some_and(|s| s.name == name))
    }

    /// Register a unique service name against an owned channel endpoint.
    ///
    /// The owner must retain ADMIN authority over the listener. The listener is used as a
    /// liveness/authority anchor; each client receives a separate channel pair.
    pub fn register(
        &mut self,
        state: &mut State,
        owner: SpaceId,
        authority: Handle,
        listener: Handle,
        name: &[u8],
    ) -> Result<(), i64> {
        let name = ServiceName::parse(name)?;
        if self.find(name).is_some() {
            return Err(status::BUSY);
        }
        state.resolve(owner, authority, ObjectType::ServiceEndpoint, Rights::ADMIN)?;
        let (listener_object, _) =
            state.resolve(owner, listener, ObjectType::Channel, Rights::ADMIN)?;
        if state.is_peer_dead(listener_object) {
            return Err(status::PEER_DEAD);
        }
        let slot = self
            .entries
            .iter()
            .position(Option::is_none)
            .ok_or(status::QUOTA_EXCEEDED)?;
        self.entries[slot] = Some(Service {
            name,
            owner,
            listener,
            pending: [Handle::INVALID; MAX_PENDING_CONNECTIONS],
            head: 0,
            len: 0,
        });
        Ok(())
    }

    /// Create a private client/server channel pair and queue the server handle for accept.
    pub fn connect(
        &mut self,
        state: &mut State,
        client: SpaceId,
        name: &[u8],
    ) -> Result<Handle, i64> {
        let name = ServiceName::parse(name)?;
        let slot = self.find(name).ok_or(status::INVALID_HANDLE)?;
        let service = self.entries[slot].ok_or(status::INTERNAL)?;
        if client == service.owner {
            return Err(status::ACCESS_DENIED);
        }
        if service.len == MAX_PENDING_CONNECTIONS {
            return Err(status::WOULD_BLOCK);
        }
        // A released or revoked listener makes the registration stale.
        let (listener_object, _) = state.resolve(
            service.owner,
            service.listener,
            ObjectType::Channel,
            Rights::ADMIN,
        )?;
        if state.is_peer_dead(listener_object) {
            return Err(status::PEER_DEAD);
        }
        if state
            .table_mut(client)
            .ok_or(status::QUOTA_EXCEEDED)?
            .free_slots()
            < 2
            || state
                .table_mut(service.owner)
                .ok_or(status::QUOTA_EXCEEDED)?
                .free_slots()
                < 1
        {
            return Err(status::QUOTA_EXCEEDED);
        }

        let (client_end, server_end) = state.create_pair(client)?;
        let server_cap = state
            .table_mut(client)
            .and_then(|table| table.remove(server_end))
            .ok_or(status::INTERNAL)?;
        let server_handle = match state
            .table_mut(service.owner)
            .and_then(|table| table.insert(server_cap))
        {
            Some(handle) => handle,
            None => {
                // Capacity was preflighted while holding the caller's state lock. This is a
                // defensive rollback for future changes to the capability-table implementation.
                state
                    .table_mut(client)
                    .and_then(|table| table.remove(client_end));
                return Err(status::QUOTA_EXCEEDED);
            }
        };

        let entry = self.entries[slot].as_mut().ok_or(status::INTERNAL)?;
        let tail = (entry.head + entry.len) % MAX_PENDING_CONNECTIONS;
        entry.pending[tail] = server_handle;
        entry.len += 1;
        Ok(client_end)
    }

    /// Accept the oldest pending connection. Only the registered service owner may accept.
    pub fn accept(&mut self, owner: SpaceId, name: &[u8]) -> Result<Option<Handle>, i64> {
        let name = ServiceName::parse(name)?;
        let slot = self.find(name).ok_or(status::INVALID_HANDLE)?;
        let service = self.entries[slot].as_mut().ok_or(status::INTERNAL)?;
        if service.owner != owner {
            return Err(status::ACCESS_DENIED);
        }
        if service.len == 0 {
            return Ok(None);
        }
        let handle = service.pending[service.head];
        service.pending[service.head] = Handle::INVALID;
        service.head = (service.head + 1) % MAX_PENDING_CONNECTIONS;
        service.len -= 1;
        Ok(Some(handle))
    }

    /// Unregister a service and release every connection that has not yet been accepted.
    /// The service's listener capability remains owned by the service process.
    pub fn unregister(
        &mut self,
        state: &mut State,
        owner: SpaceId,
        name: &[u8],
        sched: &impl IpcScheduler,
    ) -> Result<(), i64> {
        let name = ServiceName::parse(name)?;
        let slot = self.find(name).ok_or(status::INVALID_HANDLE)?;
        let service = self.entries[slot].ok_or(status::INTERNAL)?;
        if service.owner != owner {
            return Err(status::ACCESS_DENIED);
        }
        if let Some(table) = state.table_mut(owner) {
            for offset in 0..service.len {
                let index = (service.head + offset) % MAX_PENDING_CONNECTIONS;
                table.remove(service.pending[index]);
            }
        }
        self.entries[slot] = None;
        state.gc(sched);
        Ok(())
    }

    /// Remove directory entries when a service process exits. Its capability table is cleaned
    /// separately by the process teardown path.
    pub fn owner_exited(&mut self, owner: SpaceId) {
        for entry in &mut self.entries {
            if entry.is_some_and(|service| service.owner == owner) {
                *entry = None;
            }
        }
    }

    pub fn registered(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_some()).count()
    }

    pub fn pending(&self, owner: SpaceId, name: &[u8]) -> Result<usize, i64> {
        let name = ServiceName::parse(name)?;
        let slot = self.find(name).ok_or(status::INVALID_HANDLE)?;
        let service = self.entries[slot].ok_or(status::INTERNAL)?;
        if service.owner != owner {
            return Err(status::ACCESS_DENIED);
        }
        Ok(service.len)
    }
}

impl Default for ServiceDirectory {
    fn default() -> Self {
        Self::new()
    }
}

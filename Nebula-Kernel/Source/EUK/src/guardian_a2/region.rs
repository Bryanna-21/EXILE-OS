//! Region descriptions: kind, lifecycle and the full validated specification.
//! SPDX-License-Identifier: Apache-2.0

use super::boundary::Boundary;
use super::error::{A2Error, Result};
use super::permissions::Permissions;
use super::types::RegionId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RegionKind {
    KernelText = 1,
    KernelRodata = 2,
    KernelData = 3,
    DescriptorTable = 4,
    PageTable = 5,
}

impl RegionKind {
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// The only permission set a region of this kind may be registered with.
    pub const fn required_permissions(self) -> Permissions {
        match self {
            RegionKind::KernelText => Permissions::RX,
            RegionKind::KernelRodata | RegionKind::DescriptorTable => Permissions::R,
            RegionKind::KernelData | RegionKind::PageTable => Permissions::RW,
        }
    }
}

/// How a region's content may legitimately change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Lifecycle {
    /// Content must never change after its baseline is established.
    Static = 1,
    /// Content may change only through an authorised baseline update.
    Updatable = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionSpec {
    id: RegionId,
    kind: RegionKind,
    boundary: Boundary,
    permissions: Permissions,
    lifecycle: Lifecycle,
}

impl RegionSpec {
    /// Validates that the permissions match the kind (so e.g. text can never be
    /// registered writable and data never executable).
    pub fn new(
        id: RegionId,
        kind: RegionKind,
        boundary: Boundary,
        permissions: Permissions,
        lifecycle: Lifecycle,
    ) -> Result<Self> {
        if permissions != kind.required_permissions() {
            return Err(A2Error::PermissionKindMismatch);
        }
        // Executable regions must not be updatable in place: a replaced text
        // segment is a new image, which A1 must re-verify.
        if permissions.executable() && lifecycle == Lifecycle::Updatable {
            return Err(A2Error::UpdateNotPermitted);
        }
        Ok(Self {
            id,
            kind,
            boundary,
            permissions,
            lifecycle,
        })
    }

    pub const fn id(&self) -> RegionId {
        self.id
    }

    pub const fn kind(&self) -> RegionKind {
        self.kind
    }

    pub const fn boundary(&self) -> Boundary {
        self.boundary
    }

    pub const fn permissions(&self) -> Permissions {
        self.permissions
    }

    pub const fn lifecycle(&self) -> Lifecycle {
        self.lifecycle
    }
}

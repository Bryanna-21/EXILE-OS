//! `protect_4k`, `check_access` and the table-frame alias guard (Mission F3 hardening).
use super::{BORROWED, Vm, assert_clean, root_entry, rw, vm};
use crate::e3::vm::{
    backend::{MockBackend, PageTableMemory},
    frame_source::MockFrames,
    protect::AccessRequest,
    space::PageTableVm,
    space::{MapOwnership, VmError, VmHealth},
    tlb::MockTlb,
};
use crate::page_perms::Perms;

const V: u64 = 0x4000;
const P: u64 = 0x9000;

fn ro() -> Perms {
    Perms {
        read: true,
        write: false,
        execute: false,
        user: true,
    }
}
fn rx() -> Perms {
    Perms {
        read: true,
        write: false,
        execute: true,
        user: true,
    }
}
fn mapped() -> Vm {
    let mut v = vm();
    v.map_4k(V, P, rw(), BORROWED).unwrap();
    assert_clean(&v, 4, 1);
    v
}
fn leaf(v: &Vm) -> u64 {
    let w = v.walk(V).unwrap();
    v.backend.read_entry(w.table, w.index).unwrap()
}

#[test]
fn protect_changes_hardware_leaf_translation_and_records_one_invalidation() {
    let mut v = mapped();
    let before = leaf(&v);
    assert_eq!(v.protect_4k(V, ro()), Ok(rw()));
    assert_ne!(leaf(&v), before, "the leaf really changed");
    assert_eq!(leaf(&v) & 2, 0, "writable bit cleared");
    assert_eq!(leaf(&v) >> 63, 1, "still NX");
    let t = v.translate(V + 0x20).unwrap();
    assert_eq!((t.physical, t.permissions), (P + 0x20, ro()));
    assert_eq!(
        v.tlb.events[v.tlb.len - 1],
        V,
        "the changed page was invalidated"
    );
    assert_clean(&v, 4, 1);
    assert_eq!(v.protect_4k(V, rx()), Ok(ro()));
    assert_eq!(leaf(&v) >> 63, 0, "NX cleared for an executable page");
    assert_eq!(v.translate(V).unwrap().permissions, rx());
    assert_clean(&v, 4, 1);
}

#[test]
fn identical_permissions_are_a_verified_noop_without_invalidation() {
    let mut v = mapped();
    let (leaf0, events) = (leaf(&v), v.tlb.len);
    assert_eq!(v.protect_4k(V, rw()), Ok(rw()));
    assert_eq!((leaf(&v), v.tlb.len), (leaf0, events));
    assert_clean(&v, 4, 1);
}

#[test]
fn refusals_change_nothing_and_do_not_poison() {
    let mut v = mapped();
    let (leaf0, events) = (leaf(&v), v.tlb.len);
    let wx = Perms {
        read: true,
        write: true,
        execute: true,
        user: true,
    };
    let none = Perms {
        read: false,
        write: false,
        execute: false,
        user: true,
    };
    let sup = Perms {
        read: true,
        write: true,
        execute: false,
        user: false,
    };
    assert_eq!(v.protect_4k(V, wx), Err(VmError::Permission));
    assert_eq!(v.protect_4k(V, none), Err(VmError::Permission));
    assert_eq!(
        v.protect_4k(V, sup),
        Err(VmError::OutsideLayout),
        "class change"
    );
    assert_eq!(v.protect_4k(V + 1, ro()), Err(VmError::Unaligned));
    assert_eq!(v.protect_4k(0x8000, ro()), Err(VmError::NotMapped));
    assert_eq!(
        v.protect_4k(0x0001_0000_0000_0000, ro()),
        Err(VmError::NonCanonical)
    );
    assert_eq!((leaf(&v), v.tlb.len), (leaf0, events));
    assert_clean(&v, 4, 1);
}

#[test]
fn protect_refuses_huge_mappings_and_requires_nx_for_non_executable() {
    let mut v = vm();
    v.map_2m_borrowed(0x4000_0000, 0xC000_0000, rw()).unwrap();
    assert_eq!(v.protect_4k(0x4000_0000, ro()), Err(VmError::Malformed));
    assert_eq!(v.translate(0x4000_0000).unwrap().permissions, rw());
    // A CPU without NX cannot express a non-executable leaf: refused, not faked.
    use crate::e3::vm::space::VmConfig;
    let mut n: PageTableVm<MockFrames<8>, MockBackend<8>, MockTlb, 8, 8> = PageTableVm::new(
        MockFrames::new(0x10_0000),
        MockBackend::new(),
        MockTlb::new(),
        VmConfig::new(false, 52),
    )
    .unwrap();
    n.map_4k(V, P, rx(), BORROWED).unwrap();
    assert_eq!(n.protect_4k(V, ro()), Err(VmError::UnsupportedFeature));
    assert_eq!(n.translate(V).unwrap().permissions, rx());
}

#[test]
fn invalidation_failure_with_a_working_backend_restores_old_permissions() {
    let mut v = mapped();
    let w = v.walk(V).unwrap();
    let raw = |v: &Vm| v.backend.read_entry(w.table, w.index).unwrap();
    v.tlb.fail = true;
    assert_eq!(v.protect_4k(V, ro()), Err(VmError::TlbUncertain));
    // The rollback's own flush failed too (the mock fails persistently): honest poison.
    assert_eq!(v.health(), VmHealth::Poisoned);
    assert_eq!(
        raw(&v) & 2,
        2,
        "table memory was rolled back, but the CPU may still cache the read-only leaf"
    );
    assert_eq!(v.protect_4k(V, rw()), Err(VmError::Poisoned));
    assert!(
        v.recover().is_err(),
        "recovery cannot flush while the TLB keeps failing"
    );
    v.tlb.fail = false;
    v.recover().unwrap();
    assert_eq!(v.health(), VmHealth::Healthy);
    assert_eq!(raw(&v) & 2, 2, "old writable leaf verifiably restored");
    assert_eq!(v.translate(V).unwrap().permissions, rw());
    assert_eq!(
        *v.tlb.events.get(v.tlb.len - 1).unwrap(),
        u64::MAX,
        "restore ended in a full flush"
    );
    assert_clean(&v, 4, 1);
    assert_eq!(
        v.protect_4k(V, ro()),
        Ok(rw()),
        "works again after recovery"
    );
}

#[test]
fn backend_write_failure_changes_nothing() {
    let mut v = mapped();
    let (leaf0, events) = (leaf(&v), v.tlb.len);
    v.backend.fail_after_writes(0);
    assert_eq!(v.protect_4k(V, ro()), Err(VmError::Backend));
    assert_eq!((leaf(&v), v.tlb.len), (leaf0, events));
    assert_clean(&v, 4, 1);
}

#[test]
fn access_checks_use_effective_permissions() {
    let mut v = mapped();
    let r = AccessRequest::default();
    let w = AccessRequest { write: true, ..r };
    let x = AccessRequest { execute: true, ..r };
    let u = AccessRequest { user: true, ..r };
    assert!(v.check_access(V, w).is_ok() && v.check_access(V, u).is_ok());
    assert_eq!(v.check_access(V, x).err(), Some(VmError::Permission));
    assert_eq!(
        v.check_access(
            V,
            AccessRequest {
                write: true,
                execute: true,
                user: false
            }
        )
        .err(),
        Some(VmError::Permission)
    );
    v.protect_4k(V, rx()).unwrap();
    assert!(v.check_access(V, x).is_ok());
    assert_eq!(v.check_access(V, w).err(), Some(VmError::Permission));
    assert_eq!(v.check_access(0x8000, r).err(), Some(VmError::NotMapped));
    // A supervisor mapping is not accessible from user mode.
    let k = Perms {
        read: true,
        write: true,
        execute: false,
        user: false,
    };
    v.map_4k(0xffff_8000_0000_4000, 0xa000, k, BORROWED)
        .unwrap();
    assert_eq!(
        v.check_access(0xffff_8000_0000_4000, u).err(),
        Some(VmError::Permission)
    );
    assert!(v.check_access(0xffff_8000_0000_4000, w).is_ok());
}

#[test]
fn a_leaf_may_never_alias_the_address_spaces_own_table_frames() {
    let mut v = mapped();
    let root = v.root_physical();
    let table = v.walk(V).unwrap().table;
    assert_ne!(root, table);
    for frame in [root, table] {
        assert_eq!(
            v.map_4k(0x7000, frame, rw(), BORROWED),
            Err(VmError::InvalidOwnership)
        );
    }
    // Rebuild with the root at a 2 MiB boundary so a huge leaf can cover tables.
    let mut h: Vm = PageTableVm::new(
        MockFrames::new(0x20_0000),
        MockBackend::new(),
        MockTlb::new(),
        super::CFG,
    )
    .unwrap();
    assert_eq!(h.root_physical(), 0x20_0000);
    assert_eq!(
        h.map_2m_borrowed(0x4000_0000, 0x20_0000, rw()),
        Err(VmError::InvalidOwnership),
        "a 2 MiB leaf whose range contains a table"
    );
    assert_eq!(h.translate(0x4000_0000).err(), Some(VmError::NotMapped));
    assert_eq!(
        v.map_contiguous_borrowed(0x10_0000, root - 4096, 3, rw()),
        Err(VmError::InvalidOwnership),
        "a contiguous run touching a table"
    );
    assert_eq!(
        root_entry(&v, 0x7000),
        root_entry(&v, V),
        "nothing was linked for the refused maps"
    );
    assert_clean(&v, 4, 1);
    // Frames that are not tables remain mappable, so the guard is not over-broad.
    v.map_4k(0x7000, root + 0x100_0000, rw(), BORROWED).unwrap();
    // Once a table is pruned and returned, its frame is an ordinary frame again.
    v.unmap_4k(V).unwrap();
    v.unmap_4k(0x7000).unwrap();
    assert_clean(&v, 1, 0);
    v.map_4k(0x7000, table, rw(), BORROWED).unwrap();
    assert_eq!(v.translate(0x7000).unwrap().physical, table);
}

#[test]
fn owned_frame_aliasing_is_refused_for_the_wrong_lease() {
    let mut v = vm();
    let a = v.allocate_frame().unwrap();
    let b = v.allocate_frame().unwrap();
    assert_eq!(
        v.map_4k(V, a.physical(), rw(), MapOwnership::Owned(b)),
        Err(VmError::InvalidOwnership)
    );
    v.map_4k(V, a.physical(), rw(), MapOwnership::Owned(a))
        .unwrap();
    assert_eq!(
        v.release_frame(a),
        Err(VmError::InvalidOwnership),
        "still mapped"
    );
    v.protect_4k(V, ro()).unwrap();
    assert_eq!(
        v.unmap_4k(V).unwrap().ownership,
        MapOwnership::Owned(a),
        "ownership survives a permission change"
    );
    v.release_frame(a).unwrap();
    v.release_frame(b).unwrap();
}

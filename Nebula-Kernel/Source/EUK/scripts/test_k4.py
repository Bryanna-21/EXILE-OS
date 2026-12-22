#!/usr/bin/env python3
"""Run the K4 architecture/ownership audit and fail-closed reclamation tests."""
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
subprocess.run(
    [sys.executable, str(ROOT / "scripts" / "audit_k4.py")],
    cwd=ROOT,
    check=True,
)
with tempfile.TemporaryDirectory(prefix="euk-k4-") as temporary:
    work = Path(temporary)
    harness = work / "k4-policy-tests.rs"
    binary = work / "k4-policy-tests"

    def rust_path(path):
        return path.resolve().as_posix()

    harness.write_text(
        "#![allow(dead_code)]\n"
        + "pub mod thread { pub type AddressSpaceId = u64; pub const KERNEL_ADDRESS_SPACE: u64 = 0; #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Handle(pub u32); }\n"
        + "pub mod kthread { pub trait StackMemory {} pub struct ThreadParams; }\n"
        + "pub mod sched { #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum WakeOutcome { Woken, AlreadyRunnable, NotBlocked } }\n"
        + "pub mod dispatch { use crate::thread::{AddressSpaceId, Handle}; use crate::kthread::{StackMemory, ThreadParams}; use crate::sched::WakeOutcome; #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct GHandle { pub cpu: usize, pub handle: Handle } #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum ClusterError { BadCpu, AddressSpaceMismatch } pub struct Cluster<const N: usize, M: StackMemory, const C: usize>{ marker:core::marker::PhantomData<M>, address_space:AddressSpaceId } impl<const N: usize, M: StackMemory, const C: usize> Cluster<N,M,C> { pub fn new(address_space:AddressSpaceId)->Self{Self{marker:core::marker::PhantomData,address_space}} pub fn least_loaded(&self, mask:u64)->Option<usize>{ (0..C).find(|c| mask & (1u64 << c) != 0) } pub fn create_in_space_on(&self,cpu:usize,_p:ThreadParams,_a:AddressSpaceId)->Result<GHandle,ClusterError>{Ok(GHandle{cpu,handle:Handle(1)})} pub fn migrate_unstarted_handle(&self,from:usize,to:usize,source:Option<Handle>)->Result<Option<GHandle>,ClusterError>{if from>=C||to>=C||from==to{return Err(ClusterError::BadCpu)} Ok(source.map(|handle|GHandle{cpu:to,handle}))} pub fn wake_in_space(&self,_g:GHandle,expected:AddressSpaceId)->Result<WakeOutcome,ClusterError>{if expected != self.address_space {Err(ClusterError::AddressSpaceMismatch)} else {Ok(WakeOutcome::Woken)}} } }\n"
        + "pub mod e4 {\n"
        + f'#[path="{rust_path(ROOT / "src/e4/generation.rs")}"] pub mod generation;\n'
        + f'#[path="{rust_path(ROOT / "src/e4/identity.rs")}"] pub mod identity;\n'
        + "}\n"
        + f'#[path="{rust_path(ROOT / "src/e2/device_id.rs")}"] pub mod e2_device_id;\n'
        + "pub mod e2 { pub use crate::e2_device_id as device_id; }\n"
        + "pub mod dma {\n"
        + (ROOT / "src" / "dma.rs").read_text(encoding="utf-8").replace("#![no_std]\n", "", 1)
        + "\n}\n"
        + "pub mod k4 {\n"
        + f'#[path="{rust_path(ROOT / "src/k4/cpu_offline.rs")}"] pub mod cpu_offline;\n'
        + f'#[path="{rust_path(ROOT / "src/k4/process_scheduler.rs")}"] pub mod process_scheduler;\n'
        + f'#[path="{rust_path(ROOT / "src/k4/dma_policy.rs")}"] pub mod dma_policy;\n'
        + f'#[path="{rust_path(ROOT / "src/k4/driver_lifecycle.rs")}"] pub mod driver_lifecycle;\n'
        + f'#[path="{rust_path(ROOT / "src/k4/driver_fault.rs")}"] pub mod driver_fault;\n'
        + f'#[path="{rust_path(ROOT / "src/k4/cross_cpu_teardown.rs")}"] pub mod cross_cpu_teardown;\n'
        + "}\n",
        encoding="utf-8",
    )
    c = harness.read_text(encoding="utf-8")
    c = c.replace(
        "pub mod k4 {",
        "#[cfg(test)] mod process_scheduler_integration_tests { struct Mem; impl crate::kthread::StackMemory for Mem {} #[test] fn affinity_and_wake_are_bound_to_the_process_address_space() { let cluster = crate::dispatch::Cluster::<1, Mem, 4>::new(3); let thread = crate::k4::process_scheduler::create_process_thread(&cluster, 0b1111, crate::k4::process_scheduler::ProcessPlacement { pid: 9, address_space: 3, allowed_cpus: 0b0100 }, crate::kthread::ThreadParams).unwrap(); assert_eq!(thread.owner().cpu, 2); assert_eq!(crate::k4::process_scheduler::wake_process_thread(&cluster, thread), Ok(crate::sched::WakeOutcome::Woken)); let wrong = crate::dispatch::Cluster::<1, Mem, 4>::new(4); assert_eq!(crate::k4::process_scheduler::wake_process_thread(&wrong, thread), Err(crate::k4::process_scheduler::ProcessScheduleError::AddressSpaceMismatch)); } #[test] fn migration_rebinds_only_the_requested_process_owner() { let cluster = crate::dispatch::Cluster::<1, Mem, 2>::new(3); let placement = crate::k4::process_scheduler::ProcessPlacement { pid: 41, address_space: 3, allowed_cpus: 0b11 }; let requested = crate::k4::process_scheduler::create_process_thread(&cluster, 0b01, placement, crate::kthread::ThreadParams).unwrap(); let other_placement = crate::k4::process_scheduler::ProcessPlacement { pid: 42, address_space: 4, allowed_cpus: 0b11 }; let unrelated = crate::k4::process_scheduler::create_process_thread(&cluster, 0b01, other_placement, crate::kthread::ThreadParams).unwrap(); let moved = crate::k4::process_scheduler::migrate_process_thread(&cluster, placement, requested, 1).unwrap(); assert_eq!(moved.pid(), 41); assert_eq!(moved.address_space(), 3); assert_eq!(moved.owner().cpu, 1); assert_eq!(unrelated.pid(), 42); assert_eq!(unrelated.owner().cpu, 0); } }\n pub mod k4 {",
        1,
    )
    harness.write_text(c, encoding="utf-8")
    subprocess.run(
        ["rustc", "--edition=2024", "--test", "--cfg", "euk_k4_policy_harness", "-D", "warnings", str(harness), "-o", str(binary)],
        cwd=ROOT,
        check=True,
    )
    subprocess.run([str(binary), "--test-threads=1"], cwd=ROOT, check=True)
    subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "build.py"), "--k4", "--output", str(work / "kernel")],
        cwd=ROOT,
        check=True,
    )
    # Compile the combined K4 + existing SMP runtime graph without activating it
    # in the default boot path. QEMU runtime is validated by boot_test.py.
    subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "build.py"), "--k4", "--smp",
         "--output", str(work / "kernel-smp")],
        cwd=ROOT,
        check=True,
    )
print("K4 policy host tests and opt-in no_std compile passed; QEMU/hardware acceptance remains pending.")

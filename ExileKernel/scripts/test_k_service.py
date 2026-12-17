#!/usr/bin/env python3
"""Compile and run K-SERVICE's no_std lifecycle module in a small host test harness."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
RUSTC = os.environ.get("EUK_RUSTC") or shutil.which("rustc")
if not RUSTC:
    raise SystemExit("K-SERVICE tests require the pinned rustc toolchain")

STUBS = r'''
#![allow(dead_code)]
mod elf {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct LoadedImage { pub entry: u64, pub initial_sp: u64 }
}
mod process {
    use crate::{elf::LoadedImage, thread::Handle};
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Pid(pub u64);
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ProcHandle(pub u32);
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ProcState { Creating, Running, Exiting, Zombie }
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Error { Test }
    pub type ProcessError = Error;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ExitStatus { Code(i32) }
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Limits;
    pub trait ProcessEnv {}
    pub struct ProcessTable<const N: usize> { state: ProcState, pub spawn_calls: u8, pub exit_calls: u8 }
    impl<const N: usize> ProcessTable<N> {
        pub fn new() -> Self { Self { state: ProcState::Running, spawn_calls: 0, exit_calls: 0 } }
        pub fn set_state(&mut self, _: ProcHandle, state: ProcState) { self.state = state; }
        pub fn state(&self, _: ProcHandle) -> Result<ProcState, Error> { Ok(self.state) }
        pub fn spawn_elf<E: ProcessEnv>(&mut self, _: &mut E, _: Option<ProcHandle>, _: Limits, _: u64, _: &[u8]) -> Result<(ProcHandle, LoadedImage), Error> { self.spawn_calls += 1; self.state = ProcState::Running; Ok((ProcHandle(2), LoadedImage { entry: 0x1000, initial_sp: 0x8000 })) }
        pub fn pid(&self, h: ProcHandle) -> Result<Pid, Error> { Ok(Pid(h.0 as u64 + 9)) }
        pub fn exit<E: ProcessEnv>(&mut self, _: &mut E, _: ProcHandle, _: ExitStatus) -> Result<(), Error> { self.exit_calls += 1; self.state = ProcState::Zombie; Ok(()) }
        pub fn add_thread(&mut self, _: ProcHandle, _: Handle, _: Option<u64>, _: crate::tls::TlsContext) -> Result<(), Error> { Ok(()) }
        pub fn prepare_launch(&mut self, _: ProcHandle, _: Handle, _: &LoadedImage, _: u64) -> Result<(), Error> { Ok(()) }
    }
}
mod d6 {
    pub mod object {
        use crate::process::Pid;
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Owner(pub u64);
        impl Owner { pub fn from_pid(pid: Pid) -> Result<Self, ()> { if pid.0 == 0 { Err(()) } else { Ok(Self(pid.0)) } } }
    }
    pub mod capability {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Rights(pub u32);
        impl Rights { pub const REGISTER: Self = Self(1); }
    }
    pub mod handle {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Handle(pub u32);
    }
    pub mod ipc_wait {
        pub struct Env<'a, const N: usize, const S: usize>(core::marker::PhantomData<&'a ()>);
        impl<'a, const N: usize, const S: usize> Env<'a, N, S> { pub fn new() -> Self { Self(core::marker::PhantomData) } }
    }
    pub mod service {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ServiceName { bytes: [u8; 16], len: u8 }
        impl ServiceName {
            pub fn new(s: &[u8]) -> Result<Self, ()> {
                if s.is_empty() || s.len() > 16 || !s.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')) { return Err(()); }
                let mut bytes = [0; 16]; bytes[..s.len()].copy_from_slice(s);
                Ok(Self { bytes, len: s.len() as u8 })
            }
            pub fn as_bytes(&self) -> &[u8] { &self.bytes[..self.len as usize] }
        }
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ServiceId(pub u32);
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum RestartPolicy { Never, OnFailure { max: u8 }, Always { max: u8 } }
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Access { Open }
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ServiceLimits;
        impl ServiceLimits { pub const DEFAULT: Self = Self; }
        pub trait RestartHandler {
            fn request_restart(&mut self, name: &ServiceName, attempt: u8) -> bool;
        }
        pub struct NoRestart;
        impl RestartHandler for NoRestart {
            fn request_restart(&mut self, _: &ServiceName, _: u8) -> bool { false }
        }
    }
}
mod thread { #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct Handle(pub u32); }
mod tls { #[derive(Default)] pub struct TlsContext; }
#[path = "__MODULE_PATH__"]
mod k_service;
fn main() {}
'''.replace("__MODULE_PATH__", str(ROOT / "src" / "k_service" / "mod.rs").replace("\\", "\\\\"))

with tempfile.TemporaryDirectory(prefix="euk-k-service-") as td:
    source = Path(td) / "k_service_tests.rs"
    binary = Path(td) / "k_service_tests"
    source.write_text(STUBS, encoding="utf-8")
    subprocess.run([RUSTC, "--edition=2024", "--test", str(source), "-o", str(binary)], check=True)
    subprocess.run([str(binary), "--nocapture"], check=True)

//! Host-only memory adapter used by tests. Never compiled into production.
//! SPDX-License-Identifier: Apache-2.0

extern crate std;

use std::vec::Vec;

use super::boundary::Boundary;
use super::error::{A2Error, Result};
use super::measurement::MemoryView;

/// A synthetic address space: a few (base, bytes) windows kept in host memory.
/// `unreadable` windows model memory the view cannot read.
pub struct HostMemory {
    windows: Vec<(u64, Vec<u8>, bool)>,
}

impl HostMemory {
    pub fn new() -> Self {
        Self {
            windows: Vec::new(),
        }
    }

    pub fn map(&mut self, base: u64, bytes: Vec<u8>) {
        self.windows.push((base, bytes, true));
    }

    pub fn write(&mut self, base: u64, offset: usize, value: u8) {
        for w in self.windows.iter_mut() {
            if w.0 == base {
                w.1[offset] = value;
            }
        }
    }

    pub fn set_readable(&mut self, base: u64, readable: bool) {
        for w in self.windows.iter_mut() {
            if w.0 == base {
                w.2 = readable;
            }
        }
    }

    /// Replaces a window's bytes with a DIFFERENT LENGTH (a lying view).
    pub fn resize(&mut self, base: u64, new_len: usize) {
        for w in self.windows.iter_mut() {
            if w.0 == base {
                w.1.resize(new_len, 0);
            }
        }
    }
}

impl MemoryView for HostMemory {
    fn read(&self, boundary: &Boundary) -> Result<&[u8]> {
        self.windows
            .iter()
            .find(|w| w.0 == boundary.start())
            .filter(|w| w.2)
            .map(|w| w.1.as_slice())
            .ok_or(A2Error::MeasurementUnavailable)
    }
}

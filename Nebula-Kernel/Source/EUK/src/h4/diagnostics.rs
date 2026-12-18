use super::{registry::Registry, types::ResourceSnapshot};

pub fn snapshots<const N: usize>(registry: &Registry<N>) -> [Option<ResourceSnapshot>; N] {
    core::array::from_fn(|i| registry.iter().nth(i).map(|record| record.snapshot()))
}

use super::lifecycle::Lifecycle;
pub fn engage(lifecycle: &mut Lifecycle) {
    lifecycle.lock();
}

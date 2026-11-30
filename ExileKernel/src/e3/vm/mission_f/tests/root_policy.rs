use crate::e3::vm::mission_f::root_policy::{RootLifecycle, RootPolicy, RootPolicyError};

#[test]
fn activation_is_not_part_of_mission_f() {
    let policy = RootPolicy::new();
    assert_eq!(policy.state(), RootLifecycle::ConstructedInactive);
    assert_eq!(policy.request_activation(), Err(RootPolicyError::ActivationForbidden));
}

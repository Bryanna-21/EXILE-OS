//! Explicit lifecycle policy for an address-space root that must remain inactive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootLifecycle {
    ConstructedInactive,
    PreparedInactive,
    RetiredInactive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootPolicyError {
    AlreadyRetired,
    InvalidTransition,
    ActivationForbidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootPolicy {
    state: RootLifecycle,
}

impl RootPolicy {
    pub const fn new() -> Self {
        Self {
            state: RootLifecycle::ConstructedInactive,
        }
    }

    pub const fn state(&self) -> RootLifecycle {
        self.state
    }

    pub fn mark_prepared(&mut self) -> Result<(), RootPolicyError> {
        match self.state {
            RootLifecycle::ConstructedInactive => {
                self.state = RootLifecycle::PreparedInactive;
                Ok(())
            }
            RootLifecycle::PreparedInactive => Ok(()),
            RootLifecycle::RetiredInactive => Err(RootPolicyError::AlreadyRetired),
        }
    }

    pub fn retire(&mut self) -> Result<(), RootPolicyError> {
        match self.state {
            RootLifecycle::ConstructedInactive | RootLifecycle::PreparedInactive => {
                self.state = RootLifecycle::RetiredInactive;
                Ok(())
            }
            RootLifecycle::RetiredInactive => Err(RootPolicyError::AlreadyRetired),
        }
    }

    /// Deliberately has no successful path: Mission F does not implement activation.
    pub const fn request_activation(&self) -> Result<(), RootPolicyError> {
        Err(RootPolicyError::ActivationForbidden)
    }
}

impl Default for RootPolicy {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_never_enters_active_state() {
        let mut policy = RootPolicy::new();
        assert_eq!(policy.state(), RootLifecycle::ConstructedInactive);
        policy.mark_prepared().unwrap();
        assert_eq!(policy.state(), RootLifecycle::PreparedInactive);
        assert_eq!(
            policy.request_activation(),
            Err(RootPolicyError::ActivationForbidden)
        );
        policy.retire().unwrap();
        assert_eq!(policy.state(), RootLifecycle::RetiredInactive);
        assert_eq!(policy.mark_prepared(), Err(RootPolicyError::AlreadyRetired));
    }
}

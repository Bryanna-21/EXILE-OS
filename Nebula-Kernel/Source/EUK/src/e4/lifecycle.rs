//! Explicit address-space lifecycle (F4).
//!
//! `Constructing -> Live -> Draining -> Destroyed`, plus `Constructing -> Draining`
//! for a construction that has to be abandoned. States only move forward.
//! `Live` is the only state that accepts new mappings or can be activated;
//! `Draining` accepts unmaps only; `Destroyed` accepts nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleState {
    Constructing,
    Live,
    Draining,
    Destroyed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleError {
    IllegalTransition {
        from: LifecycleState,
        to: LifecycleState,
    },
    /// Operation needs a `Live` space.
    NotLive,
    /// Destruction needs the space to be inactive on every CPU.
    StillActive,
    /// `mark_inactive` without a matching `mark_active`.
    NotActive,
    /// The activation counter would overflow.
    CounterOverflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lifecycle {
    state: LifecycleState,
    activations: u32,
}

impl Lifecycle {
    pub const fn new() -> Self {
        Self {
            state: LifecycleState::Constructing,
            activations: 0,
        }
    }
    pub const fn state(&self) -> LifecycleState {
        self.state
    }
    pub const fn activations(&self) -> u32 {
        self.activations
    }
    pub const fn may_map(&self) -> bool {
        matches!(self.state, LifecycleState::Live)
    }
    pub const fn may_unmap(&self) -> bool {
        matches!(self.state, LifecycleState::Live | LifecycleState::Draining)
    }
    pub const fn may_activate(&self) -> bool {
        matches!(self.state, LifecycleState::Live)
    }

    pub fn transition(&mut self, to: LifecycleState) -> Result<(), LifecycleError> {
        use LifecycleState::*;
        let ok = matches!(
            (self.state, to),
            (Constructing, Live)
                | (Constructing, Draining)
                | (Live, Draining)
                | (Draining, Destroyed)
        );
        if !ok {
            return Err(LifecycleError::IllegalTransition {
                from: self.state,
                to,
            });
        }
        if to == Destroyed && self.activations != 0 {
            return Err(LifecycleError::StillActive);
        }
        self.state = to;
        Ok(())
    }

    pub fn mark_active(&mut self) -> Result<(), LifecycleError> {
        if !self.may_activate() {
            return Err(LifecycleError::NotLive);
        }
        self.activations = self
            .activations
            .checked_add(1)
            .ok_or(LifecycleError::CounterOverflow)?;
        Ok(())
    }

    pub fn mark_inactive(&mut self) -> Result<(), LifecycleError> {
        self.activations = self
            .activations
            .checked_sub(1)
            .ok_or(LifecycleError::NotActive)?;
        Ok(())
    }

    pub fn require_live(&self) -> Result<(), LifecycleError> {
        if self.may_map() {
            Ok(())
        } else {
            Err(LifecycleError::NotLive)
        }
    }
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use LifecycleState::*;

    #[test]
    fn only_forward_transitions_are_legal() {
        let mut l = Lifecycle::new();
        assert!(!l.may_map() && !l.may_unmap() && !l.may_activate());
        assert_eq!(
            l.transition(Destroyed),
            Err(LifecycleError::IllegalTransition {
                from: Constructing,
                to: Destroyed
            })
        );
        l.transition(Live).unwrap();
        assert!(l.may_map() && l.may_activate());
        assert_eq!(
            l.transition(Constructing),
            Err(LifecycleError::IllegalTransition {
                from: Live,
                to: Constructing
            })
        );
        l.transition(Draining).unwrap();
        assert!(!l.may_map() && l.may_unmap() && !l.may_activate());
        assert_eq!(
            l.transition(Live).err(),
            Some(LifecycleError::IllegalTransition {
                from: Draining,
                to: Live
            })
        );
        l.transition(Destroyed).unwrap();
        assert!(!l.may_unmap());
        assert!(l.transition(Destroyed).is_err());
    }

    #[test]
    fn destruction_waits_for_deactivation() {
        let mut l = Lifecycle::new();
        l.transition(Live).unwrap();
        l.mark_active().unwrap();
        l.mark_active().unwrap();
        l.transition(Draining).unwrap();
        assert_eq!(l.transition(Destroyed), Err(LifecycleError::StillActive));
        l.mark_inactive().unwrap();
        l.mark_inactive().unwrap();
        assert_eq!(l.mark_inactive(), Err(LifecycleError::NotActive));
        l.transition(Destroyed).unwrap();
        assert_eq!(l.mark_active(), Err(LifecycleError::NotLive));
    }

    #[test]
    fn abandoned_construction_can_drain() {
        let mut l = Lifecycle::new();
        l.transition(Draining).unwrap();
        l.transition(Destroyed).unwrap();
        assert_eq!(l.require_live(), Err(LifecycleError::NotLive));
    }
}

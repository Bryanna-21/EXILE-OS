//! A4 tests intentionally do not manufacture cryptographic success.
use super::*;

#[test]
fn journal_is_bounded_append_only_and_sequenced() {
    let mut journal = InitJournal::new();
    for index in 0..EVENT_CAPACITY {
        journal
            .append(InitEventKind::ValidationStarted, index as u16)
            .unwrap();
    }
    assert_eq!(journal.len(), EVENT_CAPACITY);
    assert_eq!(
        journal
            .iter()
            .map(|e| e.sequence)
            .collect::<std::vec::Vec<_>>(),
        (0..EVENT_CAPACITY as u8).collect::<std::vec::Vec<_>>()
    );
    assert_eq!(
        journal.append(InitEventKind::Activated, 0),
        Err(InitError::EventCapacityExhausted)
    );
    assert_eq!(journal.len(), EVENT_CAPACITY);
}

#[test]
fn coordinator_starts_dormant_with_empty_journal() {
    let coordinator = EarlyBoot::new();
    assert_eq!(coordinator.state(), InitState::Dormant);
    assert!(coordinator.journal().is_empty());
    assert_eq!(coordinator.journal().capacity(), EVENT_CAPACITY);
}

#[test]
fn lifecycle_states_are_explicit_and_distinct() {
    assert_ne!(InitState::Dormant, InitState::Active);
    assert_ne!(InitState::Validating, InitState::Failed);
    assert_eq!(InitState::Failed as u8, 3);
}

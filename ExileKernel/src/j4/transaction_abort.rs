use crate::j4::{
    errors::{J4Error, Result},
    transaction_state::TransactionState,
};
pub fn may_abort(state: TransactionState) -> Result<()> {
    match state {
        TransactionState::Prepared
        | TransactionState::Validated
        | TransactionState::Reserved
        | TransactionState::RecoveryRequired => Ok(()),
        _ => Err(J4Error::InvalidState),
    }
}

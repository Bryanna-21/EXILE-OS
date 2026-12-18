use crate::j4::{
    errors::{J4Error, Result},
    transaction_state::TransactionState,
};
pub fn may_commit(state: TransactionState) -> Result<()> {
    if state == TransactionState::Reserved {
        Ok(())
    } else {
        Err(J4Error::InvalidState)
    }
}

use crate::j4::{transaction_state::TransactionState,errors::{J4Error,Result}};
pub fn may_abort(state:TransactionState)->Result<()>{match state{TransactionState::Prepared|TransactionState::Validated|TransactionState::Reserved|TransactionState::RecoveryRequired=>Ok(()),_=>Err(J4Error::InvalidState)}}

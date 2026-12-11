use crate::j4::{transaction_state::TransactionState,errors::{J4Error,Result}};
pub fn may_commit(state:TransactionState)->Result<()>{if state==TransactionState::Reserved{Ok(())}else{Err(J4Error::InvalidState)}}

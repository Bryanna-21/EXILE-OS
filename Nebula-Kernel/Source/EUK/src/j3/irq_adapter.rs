use super::{
    error::{J3Error, Result},
    types::DispatchOutcome,
};
use crate::irq::Outcome;

/// Translate an outcome returned by the existing IRQ entry/dispatch path.
/// J3 never invokes an IRQ handler or manufactures an interrupt context.
pub fn translate(outcome: Outcome) -> Result<DispatchOutcome> {
    match outcome {
        Outcome::Handled => Ok(DispatchOutcome::Handled),
        Outcome::Unhandled => Ok(DispatchOutcome::Unhandled),
        Outcome::Spurious | Outcome::NotAnIrq | Outcome::BadFrame => Err(J3Error::DispatchRejected),
    }
}

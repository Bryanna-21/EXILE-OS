use super::error::{J1Error, Result};
use crate::g3::policy::{Operation, authorize};
/// Uses G3's existing metadata-only interrupt-planning authorization.
pub fn authorize_plan() -> Result<()> {
    authorize(Operation::PlanInterrupt).map_err(|_| J1Error::PolicyDenied)
}

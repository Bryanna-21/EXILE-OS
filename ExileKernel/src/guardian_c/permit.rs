use super::{
    context::GuardContext,
    epoch::PolicyEpoch,
    error::{Error, Result},
    receipt::Receipt,
};
#[derive(Debug, PartialEq, Eq)]
pub struct Permit {
    context: GuardContext,
    rule_id: u32,
    policy_epoch: PolicyEpoch,
}
impl Permit {
    pub(crate) const fn issue(
        context: GuardContext,
        rule_id: u32,
        policy_epoch: PolicyEpoch,
    ) -> Self {
        Self {
            context,
            rule_id,
            policy_epoch,
        }
    }
    pub fn consume(self, context: GuardContext, current_epoch: PolicyEpoch) -> Result<Receipt> {
        if self.context != context {
            return Err(Error::ContextMismatch);
        }
        if self.policy_epoch != current_epoch {
            return Err(Error::StalePolicy);
        }
        Ok(Receipt::new(
            self.context.domain,
            self.rule_id,
            self.policy_epoch,
            self.context.request_epoch.0,
            self.context.access.subject.id.get(),
            self.context.access.resource.id.get(),
            self.context.access.operation.id.get(),
        ))
    }
    pub const fn policy_epoch(&self) -> PolicyEpoch {
        self.policy_epoch
    }
}

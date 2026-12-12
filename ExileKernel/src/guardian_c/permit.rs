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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guardian_b::{
        ids::{OperationId, ResourceId, SubjectId},
        operation::{Kind, Operation},
        resource::{Class, Resource},
        subject::Subject,
    };
    use crate::guardian_c::{
        context::GuardContext,
        domain::Domain,
        epoch::RequestEpoch,
    };

    fn context() -> GuardContext {
        let subject = Subject::new(SubjectId::new(1).unwrap(), 1, 1);
        let resource = Resource::new(ResourceId::new(2).unwrap(), Class::Memory, 1);
        let operation = Operation::new(OperationId::new(3).unwrap(), Kind::Read);
        let access = crate::guardian_b::AccessContext::new(subject, resource, operation, 9);
        GuardContext::new(Domain::Kernel, access, RequestEpoch(9))
    }

    #[test]
    fn permit_consumption_returns_bound_receipt() {
        let context = context();
        let epoch = PolicyEpoch(crate::guardian_b::ids::Generation(4));
        let receipt = Permit::issue(context, 17, epoch)
            .consume(context, epoch)
            .unwrap();
        assert_eq!(receipt.rule_id(), 17);
        assert_eq!(receipt.request_epoch(), 9);
    }

    #[test]
    fn stale_policy_epoch_rejects_permit() {
        let context = context();
        let issued = PolicyEpoch(crate::guardian_b::ids::Generation(4));
        let current = PolicyEpoch(crate::guardian_b::ids::Generation(5));
        assert_eq!(
            Permit::issue(context, 17, issued).consume(context, current),
            Err(Error::StalePolicy)
        );
    }

    #[test]
    fn mismatched_context_rejects_permit() {
        let context = context();
        let mut other = context;
        other.request_epoch = RequestEpoch(10);
        let epoch = PolicyEpoch(crate::guardian_b::ids::Generation(4));
        assert_eq!(
            Permit::issue(context, 17, epoch).consume(other, epoch),
            Err(Error::ContextMismatch)
        );
    }
}

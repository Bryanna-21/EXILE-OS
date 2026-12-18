use super::{domain::Domain, epoch::PolicyEpoch};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receipt {
    domain: Domain,
    rule_id: u32,
    policy_epoch: PolicyEpoch,
    request_epoch: u64,
    subject_id: u32,
    resource_id: u32,
    operation_id: u32,
}
impl Receipt {
    pub(crate) const fn new(
        domain: Domain,
        rule_id: u32,
        policy_epoch: PolicyEpoch,
        request_epoch: u64,
        subject_id: u32,
        resource_id: u32,
        operation_id: u32,
    ) -> Self {
        Self {
            domain,
            rule_id,
            policy_epoch,
            request_epoch,
            subject_id,
            resource_id,
            operation_id,
        }
    }
    pub const fn domain(&self) -> Domain {
        self.domain
    }
    pub const fn rule_id(&self) -> u32 {
        self.rule_id
    }
    pub const fn policy_epoch(&self) -> PolicyEpoch {
        self.policy_epoch
    }
    pub const fn request_epoch(&self) -> u64 {
        self.request_epoch
    }
    pub const fn subject_id(&self) -> u32 {
        self.subject_id
    }
    pub const fn resource_id(&self) -> u32 {
        self.resource_id
    }
    pub const fn operation_id(&self) -> u32 {
        self.operation_id
    }
}

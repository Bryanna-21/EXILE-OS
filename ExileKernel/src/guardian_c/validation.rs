use super::{
    context::GuardContext,
    error::{Error, Result},
    resource::DomainResource,
};
pub fn validate(context: &GuardContext) -> Result<()> {
    let resource = DomainResource::new(context.domain, context.access.resource);
    if !resource.valid() {
        return Err(Error::DomainMismatch);
    }
    if context.request_epoch.0 != context.access.epoch {
        return Err(Error::ContextMismatch);
    }
    Ok(())
}

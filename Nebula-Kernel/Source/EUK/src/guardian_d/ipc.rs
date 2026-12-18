use super::{
    capability::Capability,
    endpoint::IpcEndpoint,
    error::{Error, Result},
    message::IpcMessage,
    process::ProcessRecord,
};
pub fn authorize_send(e: IpcEndpoint, m: IpcMessage, sender: ProcessRecord) -> Result<()> {
    if !sender.state.may_communicate() {
        return Err(Error::ProcessNotRunnable);
    }
    if !sender.capabilities.contains(Capability::IpcSend) {
        return Err(Error::CapabilityDenied);
    }
    if m.sender != sender.identity.subject() {
        return Err(Error::ServiceImpersonation);
    }
    if m.receiver != e.owner {
        return Err(Error::EndpointDenied);
    }
    if m.endpoint_id != e.id || m.endpoint_generation != e.generation {
        return Err(Error::InvalidMessage);
    }
    if !e.permits_send() {
        return Err(Error::EndpointDenied);
    }
    if m.byte_len > e.max_message {
        return Err(Error::MessageTooLarge);
    }
    if m.sequence == 0 {
        return Err(Error::InvalidMessage);
    }
    Ok(())
}
pub fn authorize_receive(e: IpcEndpoint, m: IpcMessage, receiver: ProcessRecord) -> Result<()> {
    if !receiver.state.may_communicate() {
        return Err(Error::ProcessNotRunnable);
    }
    if !receiver.capabilities.contains(Capability::IpcReceive) {
        return Err(Error::CapabilityDenied);
    }
    if m.receiver != receiver.identity.subject() || receiver.identity.subject() != e.owner {
        return Err(Error::EndpointDenied);
    }
    if m.endpoint_id != e.id || m.endpoint_generation != e.generation {
        return Err(Error::InvalidMessage);
    }
    if !e.permits_receive() {
        return Err(Error::EndpointDenied);
    }
    if m.byte_len > e.max_message {
        return Err(Error::MessageTooLarge);
    }
    if m.sequence == 0 {
        return Err(Error::InvalidMessage);
    }
    Ok(())
}

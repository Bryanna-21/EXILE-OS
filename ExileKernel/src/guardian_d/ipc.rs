use super::{endpoint::IpcEndpoint,error::{Error,Result},identity::ProcessIdentity,message::IpcMessage,state::ProcessState};
pub fn authorize_send(e:IpcEndpoint,m:IpcMessage,sender:ProcessIdentity,state:ProcessState)->Result<()>{
 if !state.may_communicate(){return Err(Error::ProcessNotRunnable)}
 if m.sender!=sender.subject(){return Err(Error::ServiceImpersonation)}
 if m.receiver!=e.owner{return Err(Error::EndpointDenied)}
 if m.endpoint_id!=e.id||m.endpoint_generation!=e.generation{return Err(Error::InvalidMessage)}
 if !e.permits_send(){return Err(Error::EndpointDenied)}
 if m.byte_len>e.max_message{return Err(Error::MessageTooLarge)}
 if m.sequence==0{return Err(Error::InvalidMessage)}
 Ok(())
}
pub fn authorize_receive(e:IpcEndpoint,m:IpcMessage,receiver:ProcessIdentity,state:ProcessState)->Result<()>{
 if !state.may_communicate(){return Err(Error::ProcessNotRunnable)}
 if m.receiver!=receiver.subject()||receiver.subject()!=e.owner{return Err(Error::EndpointDenied)}
 if m.endpoint_id!=e.id||m.endpoint_generation!=e.generation{return Err(Error::InvalidMessage)}
 if !e.permits_receive(){return Err(Error::EndpointDenied)}
 if m.byte_len>e.max_message{return Err(Error::MessageTooLarge)}
 if m.sequence==0{return Err(Error::InvalidMessage)}
 Ok(())
}
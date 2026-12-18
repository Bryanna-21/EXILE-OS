use crate::guardian_b::subject::Subject;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpcMessage {
    pub sender: Subject,
    pub receiver: Subject,
    pub endpoint_id: u32,
    pub endpoint_generation: u32,
    pub sequence: u64,
    pub byte_len: u32,
}

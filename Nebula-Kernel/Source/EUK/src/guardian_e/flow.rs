use super::{address::IpAddress, protocol::Protocol};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlowKey {
    pub source: IpAddress,
    pub destination: IpAddress,
    pub source_port: u16,
    pub destination_port: u16,
    pub protocol: Protocol,
    pub interface: u16,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowState {
    SynSent,
    SynReceived,
    Established,
    Closing,
    Datagram,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flow {
    pub key: FlowKey,
    pub state: FlowState,
    pub last_seen: u64,
    pub expires_at: u64,
}

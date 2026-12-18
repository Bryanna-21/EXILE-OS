use super::{
    error::{Error, Result},
    flow::{Flow, FlowKey, FlowState},
};
pub const FLOW_CAPACITY: usize = 128;
#[derive(Clone, Copy)]
pub struct ConnectionTable {
    entries: [Option<Flow>; FLOW_CAPACITY],
    len: usize,
    timeout: u64,
}
impl ConnectionTable {
    pub const fn new(timeout: u64) -> Self {
        Self {
            entries: [None; FLOW_CAPACITY],
            len: 0,
            timeout,
        }
    }
    pub fn insert(&mut self, k: FlowKey, s: FlowState, now: u64) -> Result<()> {
        if self.entries.iter().flatten().any(|f| f.key == k) {
            return Err(Error::InvalidState);
        }
        let i = self
            .entries
            .iter()
            .position(Option::is_none)
            .ok_or(Error::TableFull)?;
        let e = now.checked_add(self.timeout).ok_or(Error::InvalidLength)?;
        self.entries[i] = Some(Flow {
            key: k,
            state: s,
            last_seen: now,
            expires_at: e,
        });
        self.len += 1;
        Ok(())
    }
    pub fn find(&self, k: FlowKey) -> Option<Flow> {
        self.entries.iter().flatten().find(|f| f.key == k).copied()
    }
    pub fn transition(&mut self, k: FlowKey, n: FlowState, now: u64) -> Result<()> {
        let f = self
            .entries
            .iter_mut()
            .flatten()
            .find(|f| f.key == k)
            .ok_or(Error::InvalidState)?;
        let ok = matches!(
            (f.state, n),
            (FlowState::SynSent, FlowState::SynReceived)
                | (FlowState::SynReceived, FlowState::Established)
                | (FlowState::Established, FlowState::Closing)
                | (FlowState::Datagram, FlowState::Datagram)
        );
        if !ok {
            return Err(Error::InvalidState);
        }
        let exp = now.checked_add(self.timeout).ok_or(Error::InvalidLength)?;
        f.state = n;
        f.last_seen = now;
        f.expires_at = exp;
        Ok(())
    }
    pub fn expire(&mut self, now: u64) -> usize {
        let mut n = 0;
        for e in &mut self.entries {
            if e.map_or(false, |f| f.expires_at <= now) {
                *e = None;
                n += 1
            }
        }
        self.len -= n;
        n
    }
    pub const fn len(&self) -> usize {
        self.len
    }
}
impl Default for ConnectionTable {
    fn default() -> Self {
        Self::new(60)
    }
}

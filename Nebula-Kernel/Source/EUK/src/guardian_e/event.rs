#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreatKind {
    MalformedTraffic,
    RateAbuse,
    ConnectionAbuse,
    PolicyViolation,
    SpoofedSource,
    DnsPolicyViolation,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecurityEvent {
    pub kind: ThreatKind,
    pub severity: u8,
    pub source: [u8; 16],
    pub tick: u64,
    pub count: u32,
}
pub const EVENT_CAPACITY: usize = 64;
#[derive(Clone, Copy)]
pub struct EventQueue {
    items: [Option<SecurityEvent>; EVENT_CAPACITY],
    head: usize,
    len: usize,
    dropped: u64,
}
impl EventQueue {
    pub const fn new() -> Self {
        Self {
            items: [None; EVENT_CAPACITY],
            head: 0,
            len: 0,
            dropped: 0,
        }
    }
    pub fn push(&mut self, e: SecurityEvent) {
        if self.len == EVENT_CAPACITY {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        let i = (self.head + self.len) % EVENT_CAPACITY;
        self.items[i] = Some(e);
        self.len += 1
    }
    pub fn pop(&mut self) -> Option<SecurityEvent> {
        if self.len == 0 {
            return None;
        }
        let x = self.items[self.head].take();
        self.head = (self.head + 1) % EVENT_CAPACITY;
        self.len -= 1;
        x
    }
    pub const fn len(&self) -> usize {
        self.len
    }
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Phase {
    Cold = 0,
    MemoryReady = 1,
    TrapsReady = 2,
    ControllerReady = 3,
    TimerReady = 4,
    SchedulerReady = 5,
    Running = 6,
    Failed = 255,
}

impl Phase {
    pub fn can_advance(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Cold, Self::MemoryReady)
                | (Self::MemoryReady, Self::TrapsReady)
                | (Self::TrapsReady, Self::ControllerReady)
                | (Self::ControllerReady, Self::TimerReady)
                | (Self::TimerReady, Self::SchedulerReady)
                | (Self::SchedulerReady, Self::Running)
        )
    }
}

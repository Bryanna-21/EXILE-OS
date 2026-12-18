use super::{error::H5Error, lifecycle::WorkerState};

/// Logical lifecycle for an explicitly driven coordinator. This is deliberately
/// not a kernel thread and does not schedule itself or run in interrupt context.
#[derive(Debug, Clone, Copy, Default)]
pub struct WorkerLifecycle {
    state: WorkerState,
}
impl WorkerLifecycle {
    pub const fn new() -> Self {
        Self {
            state: WorkerState::Dormant,
        }
    }
    pub const fn state(&self) -> WorkerState {
        self.state
    }
    pub fn start(&mut self) -> Result<(), H5Error> {
        if self.state != WorkerState::Dormant {
            return Err(H5Error::WorkerState);
        }
        self.state = WorkerState::Ready;
        Ok(())
    }
    pub fn begin(&mut self) -> Result<(), H5Error> {
        if self.state != WorkerState::Ready {
            return Err(H5Error::WorkerState);
        }
        self.state = WorkerState::Running;
        Ok(())
    }
    pub fn finish(&mut self) -> Result<(), H5Error> {
        if self.state != WorkerState::Running {
            return Err(H5Error::WorkerState);
        }
        self.state = WorkerState::Ready;
        Ok(())
    }
    pub fn pause(&mut self) -> Result<(), H5Error> {
        if !matches!(self.state, WorkerState::Ready | WorkerState::Running) {
            return Err(H5Error::WorkerState);
        }
        self.state = WorkerState::Paused;
        Ok(())
    }
    pub fn resume(&mut self) -> Result<(), H5Error> {
        if self.state != WorkerState::Paused {
            return Err(H5Error::WorkerState);
        }
        self.state = WorkerState::Ready;
        Ok(())
    }
    pub fn shutdown(&mut self) -> Result<(), H5Error> {
        match self.state {
            WorkerState::Ready | WorkerState::Paused | WorkerState::Dormant => {
                self.state = WorkerState::Stopping;
                self.state = WorkerState::Stopped;
                Ok(())
            }
            _ => Err(H5Error::WorkerState),
        }
    }
    pub fn restart(&mut self) -> Result<(), H5Error> {
        if !matches!(self.state, WorkerState::Stopped | WorkerState::Faulted) {
            return Err(H5Error::WorkerState);
        }
        self.state = WorkerState::Ready;
        Ok(())
    }
    pub fn fault(&mut self) {
        self.state = WorkerState::Faulted;
    }
}

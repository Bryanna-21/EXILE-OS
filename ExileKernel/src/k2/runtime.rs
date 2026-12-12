use crate::k2::{
    controller::{select, Caps, Controller},
    error::K2Error,
    phase::Phase,
    timer::TickConfig,
    trap::TrapLifecycle,
};

pub struct Runtime {
    phase: Phase,
    controller: Option<Controller>,
    timer: Option<TickConfig>,
    traps: TrapLifecycle,
}

impl Runtime {
    pub const fn new() -> Self {
        Self {
            phase: Phase::Cold,
            controller: None,
            timer: None,
            traps: TrapLifecycle::new(),
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn selected_controller(&self) -> Option<Controller> {
        self.controller
    }

    pub fn timer_config(&self) -> Option<TickConfig> {
        self.timer
    }

    pub fn memory_ready(&mut self, ownership_checked: bool) -> Result<(), K2Error> {
        if self.phase != Phase::Cold || !ownership_checked {
            return Err(K2Error::InvalidState);
        }
        self.phase = Phase::MemoryReady;
        Ok(())
    }

    pub fn traps_ready(&mut self) -> Result<(), K2Error> {
        if self.phase != Phase::MemoryReady {
            return Err(K2Error::InvalidState);
        }
        self.traps.tables_built()?;
        self.phase = Phase::TrapsReady;
        Ok(())
    }

    pub fn controller_ready(&mut self, caps: Caps) -> Result<Controller, K2Error> {
        if self.phase != Phase::TrapsReady {
            return Err(K2Error::InvalidState);
        }
        let controller = select(caps)?;
        self.controller = Some(controller);
        self.phase = Phase::ControllerReady;
        Ok(controller)
    }

    pub fn timer_ready(&mut self, config: TickConfig) -> Result<(), K2Error> {
        if self.phase != Phase::ControllerReady {
            return Err(K2Error::InvalidState);
        }
        self.timer = Some(config.validate()?);
        self.phase = Phase::TimerReady;
        Ok(())
    }

    pub fn scheduler_ready(&mut self, interrupts_disabled: bool) -> Result<(), K2Error> {
        if self.phase != Phase::TimerReady {
            return Err(K2Error::InvalidState);
        }
        self.traps.loaded(interrupts_disabled)?;
        self.traps.fault_ready()?;
        self.phase = Phase::SchedulerReady;
        Ok(())
    }

    pub fn enter_running(&mut self, preflight_passed: bool) -> Result<(), K2Error> {
        if self.phase != Phase::SchedulerReady || !preflight_passed {
            return Err(K2Error::InvalidState);
        }
        self.phase = Phase::Running;
        Ok(())
    }
}

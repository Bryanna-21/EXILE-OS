//! Device preparation state machine. Active state never implies bus mastering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationState { Discovered, ResourcesInspected, ResourcesReserved, ResourcesMapped, Prepared, Active, Failed, Released }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationError { InvalidTransition, MissingValidation, MissingReservation, MissingMapping, DmaNotReady, BusMasterDenied }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceActivation { state: ActivationState, validated: bool, reserved: bool, mapped: bool, dma_ready: bool, bus_master_enabled: bool }
impl DeviceActivation {
    pub const fn discovered() -> Self { Self { state: ActivationState::Discovered, validated: false, reserved: false, mapped: false, dma_ready: false, bus_master_enabled: false } }
    pub const fn state(&self) -> ActivationState { self.state }
    pub const fn bus_master_enabled(&self) -> bool { self.bus_master_enabled }
    pub fn inspected(&mut self, valid: bool) -> Result<(), ActivationError> {
        if self.state != ActivationState::Discovered { return Err(ActivationError::InvalidTransition); }
        if !valid { self.state = ActivationState::Failed; return Err(ActivationError::MissingValidation); }
        self.validated = true; self.state = ActivationState::ResourcesInspected; Ok(())
    }
    pub fn reserved(&mut self) -> Result<(), ActivationError> {
        if self.state != ActivationState::ResourcesInspected { return Err(ActivationError::InvalidTransition); }
        if !self.validated { return Err(ActivationError::MissingValidation); }
        self.reserved = true; self.state = ActivationState::ResourcesReserved; Ok(())
    }
    pub fn mapped(&mut self) -> Result<(), ActivationError> {
        if self.state != ActivationState::ResourcesReserved { return Err(ActivationError::InvalidTransition); }
        if !self.reserved { return Err(ActivationError::MissingReservation); }
        self.mapped = true; self.state = ActivationState::ResourcesMapped; Ok(())
    }
    pub fn prepared(&mut self, dma_ready: bool) -> Result<(), ActivationError> {
        if self.state != ActivationState::ResourcesMapped { return Err(ActivationError::InvalidTransition); }
        if !self.mapped { return Err(ActivationError::MissingMapping); }
        self.dma_ready = dma_ready; self.state = ActivationState::Prepared; Ok(())
    }
    /// Driver activation does not enable PCI bus mastering. That requires a separate
    /// future policy path and a validated device-visible DMA mapping.
    pub fn activate(&mut self) -> Result<(), ActivationError> {
        if self.state != ActivationState::Prepared { return Err(ActivationError::InvalidTransition); }
        self.state = ActivationState::Active; Ok(())
    }
    pub fn authorize_bus_master(&self) -> Result<(), ActivationError> {
        if !self.dma_ready { return Err(ActivationError::DmaNotReady); }
        // This mission deliberately ships no bus-master enable path, even with DMA prepared.
        Err(ActivationError::BusMasterDenied)
    }
    pub fn fail(&mut self) { self.state = ActivationState::Failed; self.bus_master_enabled = false; }
    pub fn release(&mut self) -> Result<(), ActivationError> {
        if self.state == ActivationState::Released { return Err(ActivationError::InvalidTransition); }
        self.bus_master_enabled = false; self.state = ActivationState::Released; Ok(())
    }
}

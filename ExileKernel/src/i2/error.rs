#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum I2Error {
    InvalidSource, InvalidMode, InvalidAffinity, InvalidDestination, InvalidDescriptor,
    NoCpuAvailable, DeviceUnknown, DeviceMismatch, RouteCapacity, RouteNotFound,
    StaleRoute, RouteBusy, InvalidTransition, VectorExhausted, VectorUnavailable,
    HandlerAlreadyBound, HandlerNotBound, NotOwner, PolicyDenied, Unsupported,
    NotAttached, ControllerFault, ReservedVector, InvalidCpu, DuplicateRoute,
    AuditFailed, GenerationExhausted,
}
pub type Result<T> = core::result::Result<T, I2Error>;

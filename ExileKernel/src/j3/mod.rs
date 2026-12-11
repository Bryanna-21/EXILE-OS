
//! J3 bounded software interrupt delivery and completion coordination.
//! This module is opt-in, explicitly driven, and never activated by the boot path.
pub mod acknowledgement;
pub mod admission;
pub mod audit;
pub mod cancellation;
pub mod completion;
pub mod completion_token;
pub mod deferred;
pub mod delivery;
pub mod dispatch;
pub mod error;
pub mod generation;
pub mod identity;
pub mod inflight;
pub mod irq_adapter;
pub mod j2_adapter;
pub mod mock;
pub mod policy;
pub mod queue;
pub mod recovery;
pub mod registry;
pub mod request;
pub mod statistics;
pub mod timeout;
pub mod types;
pub mod validation;
#[cfg(test)]
mod tests;

pub const HARDWARE_ACTIVATION_PERMITTED: bool = false;
pub const USE_EXISTING_J2_BINDINGS: bool = true;
pub const USE_EXISTING_IRQ_DISPATCH: bool = true;
pub const BACKGROUND_WORKER_ENABLED: bool = false;

pub use completion_token::CompletionToken;
pub use error::{J3Error, Result};
pub use identity::CompletionOwner;
pub use policy::DeliveryPolicy;
pub use registry::DeliveryCoordinator;
pub use request::DeliveryRequest;
pub use types::{DeliveryHandle, DeliveryId, DeliveryState, DispatchOutcome};

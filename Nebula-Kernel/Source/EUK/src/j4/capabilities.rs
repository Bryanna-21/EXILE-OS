use crate::j4::{
    destination::Destination,
    errors::{J4Error, Result},
    polarity::Polarity,
    trigger::Trigger,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    trigger_mask: u8,
    polarity_mask: u8,
    max_destinations: u16,
    fixed_destination: bool,
    broadcast: bool,
}
impl Capabilities {
    pub const fn new(
        trigger_mask: u8,
        polarity_mask: u8,
        max_destinations: u16,
        fixed_destination: bool,
        broadcast: bool,
    ) -> Option<Self> {
        if trigger_mask == 0
            || trigger_mask & !3 != 0
            || polarity_mask == 0
            || polarity_mask & !3 != 0
            || max_destinations == 0
        {
            None
        } else {
            Some(Self {
                trigger_mask,
                polarity_mask,
                max_destinations,
                fixed_destination,
                broadcast,
            })
        }
    }
    pub const fn conservative() -> Self {
        Self {
            trigger_mask: 1,
            polarity_mask: 1,
            max_destinations: 1,
            fixed_destination: true,
            broadcast: false,
        }
    }
    pub fn supports(&self, t: Trigger, p: Polarity, d: Destination) -> Result<()> {
        if self.trigger_mask & t.bit() == 0 || self.polarity_mask & p.bit() == 0 {
            return Err(J4Error::CapabilityMismatch);
        }
        match d {
            Destination::Cpu(_) => {
                if !self.fixed_destination {
                    return Err(J4Error::DestinationRejected);
                }
            }
            Destination::AnyCpu => {
                if !self.broadcast || self.max_destinations < 2 {
                    return Err(J4Error::DestinationRejected);
                }
            }
        }
        Ok(())
    }
    pub const fn max_destinations(&self) -> u16 {
        self.max_destinations
    }
}

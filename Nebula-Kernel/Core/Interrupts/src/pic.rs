//! Shared legacy 8259 PIC vector and remap policy.
#![allow(dead_code)]

pub const PIC1_CMD: u16 = 0x20;
pub const PIC1_DATA: u16 = 0x21;
pub const PIC2_CMD: u16 = 0xA0;
pub const PIC2_DATA: u16 = 0xA1;
pub const PIC_EOI: u8 = 0x20;
pub const IRQ_COUNT: u8 = 16;
pub const CASCADE: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PicError {
    Offset,
    InvalidIrq,
}

/// IRQ2 is reserved for the master/slave cascade and cannot be routed as a device source.
pub fn validate_irq(irq: u8) -> Result<(), PicError> {
    if irq >= IRQ_COUNT || irq == CASCADE {
        Err(PicError::InvalidIrq)
    } else {
        Ok(())
    }
}

/// Acknowledgement ordering for one legacy PIC IRQ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PicEoiPlan {
    /// Slave PIC must be acknowledged before the master cascade line.
    pub slave: bool,
    /// Master PIC must be acknowledged for every valid IRQ.
    pub master: bool,
}

/// Shared non-specific EOI ordering. Spurious IRQ7/IRQ15 handling remains a separate policy:
/// a spurious IRQ15 must acknowledge only the master cascade line.
pub fn pic_eoi_plan(irq: u8) -> Result<PicEoiPlan, PicError> {
    if irq >= IRQ_COUNT {
        return Err(PicError::InvalidIrq);
    }
    Ok(PicEoiPlan {
        slave: irq >= 8,
        master: true,
    })
}

/// Exact ICW/OCW writes for remapping both 8259s and applying the caller's masks.
pub fn pic_sequence(
    base1: u8,
    base2: u8,
    mask1: u8,
    mask2: u8,
) -> Result<[(u16, u8); 10], PicError> {
    if base1 < 32 || base2 < 32 || base1 % 8 != 0 || base2 % 8 != 0 || base1.abs_diff(base2) < 8 {
        return Err(PicError::Offset);
    }
    Ok([
        (PIC1_CMD, 0x11),
        (PIC2_CMD, 0x11),
        (PIC1_DATA, base1),
        (PIC2_DATA, base2),
        (PIC1_DATA, 4),
        (PIC2_DATA, 2),
        (PIC1_DATA, 0x01),
        (PIC2_DATA, 0x01),
        (PIC1_DATA, mask1),
        (PIC2_DATA, mask2),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pic_policy_rejects_reserved_cascade_and_out_of_range_irqs() {
        assert_eq!(validate_irq(0), Ok(()));
        assert_eq!(validate_irq(15), Ok(()));
        assert_eq!(validate_irq(CASCADE), Err(PicError::InvalidIrq));
        assert_eq!(validate_irq(16), Err(PicError::InvalidIrq));
    }

    #[test]
    fn pic_eoi_plan_acknowledges_slave_before_master() {
        assert_eq!(
            pic_eoi_plan(0),
            Ok(PicEoiPlan {
                slave: false,
                master: true
            })
        );
        assert_eq!(
            pic_eoi_plan(8),
            Ok(PicEoiPlan {
                slave: true,
                master: true
            })
        );
        assert_eq!(
            pic_eoi_plan(15),
            Ok(PicEoiPlan {
                slave: true,
                master: true
            })
        );
        assert_eq!(pic_eoi_plan(16), Err(PicError::InvalidIrq));
    }

    #[test]
    fn pic_remap_sequence_is_shared_and_exact() {
        assert_eq!(
            pic_sequence(0x20, 0x28, 0xFE, 0xFF),
            Ok([
                (PIC1_CMD, 0x11),
                (PIC2_CMD, 0x11),
                (PIC1_DATA, 0x20),
                (PIC2_DATA, 0x28),
                (PIC1_DATA, 4),
                (PIC2_DATA, 2),
                (PIC1_DATA, 1),
                (PIC2_DATA, 1),
                (PIC1_DATA, 0xFE),
                (PIC2_DATA, 0xFF),
            ])
        );
        assert_eq!(pic_sequence(0x10, 0x28, 0, 0), Err(PicError::Offset));
        assert_eq!(pic_sequence(0x20, 0x24, 0, 0), Err(PicError::Offset));
    }
}

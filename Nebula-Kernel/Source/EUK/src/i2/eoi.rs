#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EoiPolicy {
    Normal,
    SpuriousNoEoi,
    SpuriousMasterOnly,
}
pub const fn policy_for(irq: u8, spurious: bool) -> EoiPolicy {
    if !spurious {
        EoiPolicy::Normal
    } else if irq == 15 {
        EoiPolicy::SpuriousMasterOnly
    } else {
        EoiPolicy::SpuriousNoEoi
    }
}

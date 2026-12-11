#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerKind {
    Pic8259,
    IoApic,
    LocalApic,
    MsiRemapping,
    Software,
    Unknown,
}
impl ControllerKind {
    pub const fn hardware_backed(self) -> bool {
        !matches!(self, Self::Software)
    }
}

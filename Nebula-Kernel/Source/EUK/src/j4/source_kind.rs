#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    LegacyLine,
    PciMsi,
    Platform,
    Software,
    Reserved,
}
impl SourceKind {
    pub const fn is_reserved(self) -> bool {
        matches!(self, Self::Reserved)
    }
}

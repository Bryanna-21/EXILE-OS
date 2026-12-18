use crate::j4::{
    controller_kind::ControllerKind,
    errors::{J4Error, Result},
    source_kind::SourceKind,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoutingPolicy {
    pub allow_legacy: bool,
    pub allow_msi: bool,
    pub allow_platform: bool,
    pub allow_software: bool,
    pub max_live_routes: u16,
}
impl RoutingPolicy {
    pub const fn conservative() -> Self {
        Self {
            allow_legacy: true,
            allow_msi: false,
            allow_platform: true,
            allow_software: true,
            max_live_routes: 128,
        }
    }
    pub fn permits(&self, s: SourceKind, c: ControllerKind) -> Result<()> {
        let allowed = match s {
            SourceKind::LegacyLine => {
                self.allow_legacy && matches!(c, ControllerKind::Pic8259 | ControllerKind::IoApic)
            }
            SourceKind::PciMsi => {
                self.allow_msi
                    && matches!(c, ControllerKind::MsiRemapping | ControllerKind::LocalApic)
            }
            SourceKind::Platform => self.allow_platform && !matches!(c, ControllerKind::Unknown),
            SourceKind::Software => self.allow_software && c == ControllerKind::Software,
            SourceKind::Reserved => false,
        };
        if allowed {
            Ok(())
        } else {
            Err(J4Error::PolicyDenied)
        }
    }
}

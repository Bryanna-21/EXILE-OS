#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pressure { #[default] Normal, Elevated, High, Critical }
pub fn classify(free_pages: u64, managed_pages: u64, elevated: u8, high: u8, critical: u8) -> Pressure {
    if managed_pages == 0 { return Pressure::Critical; }
    let pct = ((free_pages.min(managed_pages) as u128) * 100 / managed_pages as u128) as u8;
    if pct <= critical { Pressure::Critical }
    else if pct <= high { Pressure::High }
    else if pct <= elevated { Pressure::Elevated }
    else { Pressure::Normal }
}

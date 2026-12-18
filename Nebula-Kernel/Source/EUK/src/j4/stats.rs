#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Statistics {
    pub controllers_live: u16,
    pub sources_live: u16,
    pub routes_live: u16,
    pub transactions_live: u16,
    pub route_high_water: u16,
    pub transaction_high_water: u16,
    pub rejected: u64,
}

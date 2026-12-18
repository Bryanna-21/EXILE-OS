use super::logging::LogRecord;
pub const fn checksum_valid(r: LogRecord) -> bool {
    r.checksum
        == (r.sequence.rotate_left(13)
            ^ r.event.subject.rotate_left(7)
            ^ r.event.object
            ^ r.event.tick
            ^ (r.event.severity as u64))
}
pub const fn verify_chain(records: &[LogRecord]) -> bool {
    let mut i = 0;
    while i < records.len() {
        if !checksum_valid(records[i]) {
            return false;
        }
        if i > 0 {
            let Some(expected) = records[i - 1].sequence.checked_add(1) else {
                return false;
            };
            if records[i].sequence != expected {
                return false;
            }
        }
        i += 1
    }
    true
}

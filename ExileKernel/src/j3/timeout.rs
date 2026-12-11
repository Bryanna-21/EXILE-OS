
use super::delivery::DeliveryRecord;
pub(super) fn expired(record: DeliveryRecord, now: u64) -> bool {
    now >= record.deadline
}

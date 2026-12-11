
# J3 failure and recovery

## Admission failures

Validation, J2 binding, vector membership, duplicate identity, in-flight limit and registry capacity are checked before a record is published. Failed admission does not increment in-flight accounting or consume a slot.

## Dispatch failures

The caller first marks the delivery with `begin_irq_delivery`, then immediately invokes the authoritative IRQ path, which owns handler invocation and per-vector in-flight accounting. The caller passes its returned `irq::Outcome` to `record_irq_outcome`. If J3 can no longer validate the binding, the outcome is unsupported, or the record has expired, J3 retains the delivery in `RecoveryRequired`; it does not decrement delivery in-flight accounting or pretend completion.

A dispatch-started record with no known outcome cannot be cancelled or returned to `Admitted`: the handler may already have run. `recover_delivery` may extend its reconciliation deadline while keeping it in `RecoveryRequired`; the caller can then retry outcome recording if the same binding remains valid. It never causes the handler to run again.

## Acknowledgement and completion

Wrong-owner acknowledgement leaves state unchanged. Direct acknowledgement retires the slot generation and decrements the delivery in-flight count once. Deferred completion requires the exact non-clonable token, matching owner label, generation and queue entry. Repeated completion sees a stale generation.

## Queue exhaustion

A free queue slot is reserved before the delivery state changes. If the queue is full, the record remains `AwaitingAcknowledgement`; no ownership is lost.

## Timeout

`expire(now)` marks due records `RecoveryRequired`, retaining queue entries and in-flight accounting. For a deferred record, `recover_completion` verifies the original queue entry and updates both the record and queue deadline before restoring `Deferred`. For a non-deferred record, `recover_delivery` restores either `Admitted` or `AwaitingAcknowledgement` according to whether dispatch already ran.

## Audit

The audit compares active records, generation and slot identity, queue entries, queued-record references, in-flight accounting and dispatch-active count. A violation is reported; the audit does not mutate or repair ownership.

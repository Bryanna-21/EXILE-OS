# H5 lifecycle

H5 starts in Dormant. `start()` moves it to Ready. A tick transitions Ready → Running → Ready. A failure threshold can transition the logical worker to Paused; a later explicit tick at or after the backoff deadline resumes it. `shutdown()` transitions Ready/Paused/Dormant through Stopping to Stopped. `restart()` is explicit and accepted only from Stopped or Faulted.

There is no actual kernel worker thread. H5 performs no scheduling, timer registration, interrupt work, or boot-time startup. Shutdown does not drop H3/H2 resources and is safe because H5 owns no handles.

The synchronous `&mut` API prevents overlapping calls through safe Rust borrowing. It does not promise cross-CPU lock-free or lock-based operation.

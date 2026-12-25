# Known limitations and integration blockers

1. No stable supported D5 process-launch/termination interface is wired to this policy core.
2. No D6 user-space service-directory registration/lookup client or request-response transport is wired.
3. No safe handle-transfer, cancellation, timeout, or IPC authorization adapter is included.
4. Restart policy is metadata plus an explicit restart_failed() operation; there is no persistent supervisor loop or backoff scheduler.
5. Health checks are callback-driven and do not establish process liveness.
6. Service definitions are in-memory only; no signed/persistent manifest parser exists.
7. The manager is hosted C++17 and has no target OS integration evidence.
8. Writable FAT32, journaling/recovery, a production network stack, identity/authentication, desktop, package manager, native SDK, installer/updater and release signing remain separate milestones requiring implementation and verification.

The next integration gate is an adapter against the repository's existing supported process and D6 service interfaces. Do not fabricate a replacement ABI if those interfaces are insufficient.

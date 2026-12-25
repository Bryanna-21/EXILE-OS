# Implementation report

This delivery adds a hosted C++17 service lifecycle policy core to the existing userland service tree.

Implemented:
- named service definitions, dependency metadata and restart policy;
- duplicate/invalid registration rejection;
- dependency-ordered startup and cycle detection;
- reverse dependency shutdown;
- rollback of services started by a failed start request;
- callback-driven health checks and explicit failed state;
- thread-safe state snapshots and generation counters.

The existing repository work intended for future integration includes the VFS and Storage Manager foundations and Nebula D6 capability/handle/IPC primitives. This component does not replace those systems.

Not implemented by this component:
- D5 process launch/termination adapter;
- D6 service-directory registration/lookup client;
- ring-3 IPC transport;
- persistent service registry or daemon executable;
- boot-time service startup or a supervisor/backoff loop.

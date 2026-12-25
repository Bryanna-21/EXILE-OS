# EXILE-OS Service Manager foundation

This is a hosted C++17 service lifecycle and dependency-policy core.

It provides:
- service registration and validation;
- dependency-ordered startup and cycle detection;
- dependent-first shutdown;
- rollback of services started by a failed start request;
- health callback state transitions and generation snapshots;
- explicit restart requests for failed services.

## Integration boundary

The manager deliberately accepts callbacks. It does **not** launch Nebula processes,
register with the D6 service directory, provide a ring-3 IPC transport, or supervise
real process liveness. Those callbacks must be connected through the repository's
approved D5 process lifecycle and D6 service interfaces before this can be treated
as a production service supervisor.

Build and run the isolated hosted tests with:

```sh
cmake -S Tests/ServiceManager -B build/service-manager
cmake --build build/service-manager
ctest --test-dir build/service-manager --output-on-failure
```

This component does not alter the kernel or default boot path.

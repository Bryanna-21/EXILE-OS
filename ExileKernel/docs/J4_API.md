# J4 API

Primary entry point: `j4::registry::InterruptFabric<C,S,R,T>`.

- `new(registry_tag, policy)` creates an isolated bounded fabric.
- `register_controller(ControllerDescriptor)` and `register_source(SourceDescriptor)` publish validated metadata and return non-clonable generation-bound handles.
- `retire_controller(handle, owner)` / `retire_source(handle, owner)` require the recorded owner and reject stale handles or objects still referenced by a route.
- `prepare_route(controller, source, owner, destination)` requires the caller to match both the controller and source owner, validates capabilities/policy/destination, and reserves a transaction.
- `commit(transaction)` publishes a software route and returns a non-clonable `RouteHandle`.
- `abort(transaction)` atomically removes an uncommitted reservation. `require_recovery(transaction)` explicitly marks an ambiguous future backend outcome; such a transaction cannot commit and must be explicitly aborted/recovered.
- `retire_route(route, owner)` releases an active route exactly once.
- `route_state`, `accounting`, `statistics`, `diagnostics`, and `audit` provide bounded diagnostics; failure records use a fixed 16-entry ring.

`Capabilities::new` accepts trigger and polarity bitmasks, a destination limit, and fixed/broadcast support. Zero or unknown bits are rejected. `RoutingPolicy::conservative` allows legacy, platform and software source classes, but denies PCI MSI until a later policy/backend mission explicitly opts in.

`hardware::perform` always returns `HardwareStatus::Unsupported`. It is an explicit boundary marker, not a backend stub that reports success.

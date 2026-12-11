# J1 API

- `InterruptRequest`: E2 device, nonzero holder, MSI/MSI-X mode, vector count.
- `DeviceAuthority`: read-only registered-device check. `i1_adapter.rs` implements it
  for I1 `DeviceTable`.
- `InterruptRegistry<N,V>::new(tag)`: bounded registry over G3's `VectorPool<V>`.
- `reserve(request, devices)`: G3 policy, I1 device identity and count validation,
  then transactional vector allocation; returns a non-clonable handle.
- `begin_release(handle, caller)`: verify the caller-supplied `HolderId` label and mark pending. The label is not an authenticated principal credential; possession of the non-clonable handle is the capability.
- `complete_release(ticket)`: release G3 leases, retaining failed obligations.
- `release(handle, caller)`: convenience wrapper for the two-phase release.
- `recover_pending()`: retry pending obligations.
- `active_for_device(device)`: counts all live records, including pending ones.
- `audit()`: verify generations, vector counts, G3 ownership and uniqueness.

MSI vector counts must be powers of two from 1 to 32. MSI-X counts may be 1 to 32.
These are J1 allocation bounds, not claims about hardware capabilities or programming.

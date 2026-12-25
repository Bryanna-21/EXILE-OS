# Security report

The lifecycle core validates non-empty service names and mandatory start/stop callbacks, rejects duplicate names, detects dependency cycles, serializes lifecycle operations, and protects observable state with a mutex. Callback exceptions are contained and reported as failure.

This is not a security boundary. Callback code executes in the caller's process and has the caller's authority. There is no authentication, capability assignment, process isolation, sandbox, signed service manifest, privilege separation, or kernel-enforced access control in this tranche. Do not use it as a privileged production supervisor until the approved Nebula process and D6 capability adapters exist and are tested.

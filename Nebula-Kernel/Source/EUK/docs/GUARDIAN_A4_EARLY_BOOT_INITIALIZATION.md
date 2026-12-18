# GUARDIAN A4 — Early Boot Initialization and Enforcement Gate

## Scope

A4 is a standalone, allocation-free coordinator over A1, A2 and A3. It
requires A1 to be Verified, verifies the A1 measurement chain, confirms that
the A3 authorization token names an image identity present in both a Verified
result and image measurement in the same A1 session, validates A2 evidence,
and activates the caller-owned A2 monitor once.

The coordinator has explicit Dormant, Validating, Active and Failed states
and a fixed-capacity append-only lifecycle journal. Failed initialization is
terminal for that coordinator instance.

## Deliberate non-integration

A4 is not declared in kernel.rs and is not called by the default boot path.
It does not alter Kernel/, boot assembly, loader configuration, page tables,
memory permissions, interrupts, devices or kernel build flags.

## Security limitations

A1's production signature verifier currently fails closed because production
signature verification and loader-provided signed metadata are unavailable.
Therefore A4 cannot currently complete a real production boot authorization.
Host tests do not manufacture cryptographic success and are not Secure Boot
evidence.

A2 still lacks a production physical-memory reader and hardware memory
protection integration. Activating its software monitor is not equivalent
to complete kernel enforcement. A4 proves sequencing and evidence binding
only; it does not claim system-wide protection.

## Validation

test_guardian_a4.py compiles the subsystem as no_std with warnings denied
and runs isolated host tests. audit_guardian_a4.py enforces additive-only
scope and verifies the default boot path and dependency surface are unchanged.

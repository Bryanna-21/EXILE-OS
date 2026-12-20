# GUARDIAN Phase E Verification

Run `python3 Nebula-Kernel/Source/EUK/scripts/audit_guardian_e.py` and `python3 Nebula-Kernel/Source/EUK/scripts/test_guardian_e.py`.

The test harness compiles the module as `no_std` and as a host test binary using the repository Rust toolchain. Tests cover IPv4/UDP parsing, malformed lengths, TCP header validation, default-deny filtering, atomic policy replacement, TCP state-transition rejection, flow expiry, rate limiting, bounded event overflow, DNS name bounds, IPv6 truncation and detection thresholds.

These are host/static proofs only. They do not establish live NIC enforcement, QEMU network behavior, physical hardware behavior or system-wide network isolation.

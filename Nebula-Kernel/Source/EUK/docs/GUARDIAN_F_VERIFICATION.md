# GUARDIAN Phase F Verification

Run `python3 Nebula-Kernel/Source/EUK/scripts/audit_guardian_f.py` and `python3 Nebula-Kernel/Source/EUK/scripts/test_guardian_f.py`.

The host tests cover bounded monitoring, repeat-event classification, authorized/versioned policy updates, atomic invalid-update rejection, lockdown/recovery permissions, administrator-gated lockdown, bounded sequenced logs, evidence-class separation and integration-receipt event generation.

These tests do not prove live subsystem mediation, cryptographic audit integrity, persistent storage, QEMU behavior or physical hardware security. System call sites and boot integration remain unconnected until explicitly reviewed and authorized.

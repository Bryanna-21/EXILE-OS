# GUARDIAN Phase F Threat Model

Threats include event floods, repeated denials, weak-signal overreaction, unauthorized administration, stale policy updates, unauthorized recovery, log exhaustion and loss of recovery access.

Controls include fixed-capacity event/log storage, explicit drop counters, deterministic thresholds, non-destructive recommendations, authenticated rights, expected-version policy updates, explicit recovery operation grants and a restricted recovery state.

The bounded log checksum is an accidental-corruption diagnostic, not a cryptographic integrity guarantee. No cryptographic key storage, signature verification, secure log persistence, remote export transport or tamper-proof hardware is implemented here.

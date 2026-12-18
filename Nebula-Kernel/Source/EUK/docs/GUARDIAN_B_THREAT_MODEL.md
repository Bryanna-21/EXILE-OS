# GUARDIAN Phase B Threat Model

Controls: nonzero typed identities, exact-match rules, empty-policy deny, duplicate rejection, stale-update rejection, checked generations, dormant and lockdown denial, restricted boot denial, bounded audit with fail-closed overflow. Residual risks: no caller authentication, no privileged call-site integration, no hardware enforcement, no synchronization or persistent audit store. Do not claim system-wide zero trust until complete mediation is implemented.

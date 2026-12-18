# GUARDIAN Phase C Verification

CI compiles the combined A1/A2/Phase B/Phase C module graph as `no_std`, runs Phase C host tests, then reruns Phase B and A1/A2 regression harnesses. Scope audits ensure the new domain guard tree remains separate and the default boot path remains unchanged. These tests do not prove all kernel call sites are mediated.

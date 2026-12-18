# GUARDIAN Phase B

Standalone default-deny authorization core. Exact typed subject/resource/operation matching; bounded policy and audit storage; generation-checked updates; sticky lockdown. A1 validation is consumed through its A2 public Grant API. A2 runtime trust is read-only. The module is not wired into kernel.rs or the default boot path. This is not yet complete mediation or hardware enforcement.

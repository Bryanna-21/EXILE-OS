# GUARDIAN Phase D Verification

The Phase D workflow compiles the combined A1/A2/B/C/D graph as no_std with warnings denied, runs Phase D host tests, and reruns Phase C, B, A2, and A1 regression harnesses. The scope audit checks the 20-file Phase D Rust inventory, required security controls, forbidden dependencies, allowlisted paths, and unchanged protected kernel/default-boot paths.

Host and static-audit evidence do not establish runtime scheduler, loader, IPC transport, service-manager, address-space, QEMU, or physical-hardware enforcement. Those require later controlled integration and independent tests.
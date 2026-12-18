# GUARDIAN Phase E — Network Firewall and Threat Detection

Phase E is an independent, allocation-free Rust `no_std` network-security layer. It is not wired into the active network stack or device transmit path.

## Components
- Bounded IPv4/IPv6 parsing with checked lengths and explicit rejection of unsupported IPv6 extension/fragment headers.
- TCP/UDP header validation, ICMP header parsing, DNS header/name-boundary helpers, and Internet checksum utility.
- Ordered inbound/outbound rules with interface, address, protocol and port selectors. Default action is deny.
- Atomic fixed-capacity policy replacement with a monotonically increasing generation.
- Fixed-capacity flow tracking, validated TCP state transitions, expiry, and token-bucket rate limiting.
- Bounded event queue and deterministic threshold-based detection recommendations.

## Enforcement contract
The caller must invoke parsing before policy evaluation and must honor a deny result before transmission or delivery. No packet is accepted merely because parsing succeeded. Connection state is not an authorization grant; every packet still requires policy evaluation.

## Integration boundary
No network stack, NIC driver, interrupt callback, DNS resolver, DHCP client, routing table or transmit queue is modified. Integration requires explicit call sites and tests at ingress and egress.

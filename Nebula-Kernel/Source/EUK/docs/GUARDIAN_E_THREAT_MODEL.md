# GUARDIAN Phase E Threat Model

## In scope
Malformed/truncated headers, length overflow, unsupported protocols, fragment ambiguity, invalid TCP/UDP header lengths, unauthorized traffic, interface/rule mismatch, invalid TCP state transitions, connection-table exhaustion, rate abuse and event-queue flooding.

## Controls
Checked slices and arithmetic; strict header minima; explicit unsupported-protocol rejection; deny-by-default ordered rules; fixed-capacity connection and event tables; monotonic expiry; token-bucket throttling; and drop-on-event-overflow with a dropped counter.

## Limitations
This layer does not implement full TCP reassembly, IP fragment reassembly, IPv6 extension traversal, cryptographic validation, transport checksums, routing, NAT, DNSSEC, encrypted DNS, DHCP lease management or live packet interception. DNS parsing is a bounded header/name helper, not a complete resolver. Source-address anti-spoofing requires trusted interface/route metadata and is not claimed here.

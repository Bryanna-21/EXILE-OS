from pathlib import Path
R=Path(__file__).resolve().parents[1]; D=R/"src/guardian_e"
EXPECTED={"address.rs","checksum.rs","connection.rs","detection.rs","dns.rs","error.rs","event.rs","firewall.rs","flow.rs","icmp.rs","ipv4.rs","ipv6.rs","limiter.rs","mod.rs","packet.rs","policy.rs","protocol.rs","response.rs","tcp.rs","tests.rs","udp.rs"}
actual={p.name for p in D.glob("*.rs")}
assert actual==EXPECTED,(sorted(EXPECTED-actual),sorted(actual-EXPECTED))
for p in D.glob("*.rs"):
 s=p.read_text()
 assert "unsafe" not in s, f"unsafe code in {p.name}"
assert "Action::Deny" in (D/"firewall.rs").read_text()
print("GUARDIAN Phase E source-scope audit passed")

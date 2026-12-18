use super::*;
fn pkt() -> PacketView {
    PacketView {
        source: address::IpAddress::V4([10, 0, 0, 1]),
        destination: address::IpAddress::V4([10, 0, 0, 2]),
        protocol: protocol::Protocol::Udp,
        source_port: Some(1000),
        destination_port: Some(53),
        header_len: 20,
        packet_len: 28,
        ttl: 64,
    }
}
#[test]
fn ipv4_udp_packet_is_parsed() {
    let mut b = [0u8; 28];
    b[0] = 0x45;
    b[3] = 28;
    b[8] = 64;
    b[9] = 17;
    b[12..16].copy_from_slice(&[10, 0, 0, 1]);
    b[16..20].copy_from_slice(&[10, 0, 0, 2]);
    b[20..22].copy_from_slice(&1000u16.to_be_bytes());
    b[22..24].copy_from_slice(&53u16.to_be_bytes());
    b[25] = 8;
    assert_eq!(parse_packet(&b).unwrap().destination_port, Some(53));
}
#[test]
fn ipv4_rejects_length_overrun() {
    let mut b = [0u8; 20];
    b[0] = 0x45;
    b[3] = 40;
    assert_eq!(parse_packet(&b), Err(Error::InvalidLength));
}
#[test]
fn tcp_rejects_invalid_data_offset() {
    let mut b = [0u8; 20];
    b[12] = 0x40;
    assert_eq!(tcp::parse(&b), Err(Error::MalformedHeader));
}
#[test]
fn firewall_is_default_deny() {
    assert_eq!(
        firewall::Firewall::new().evaluate(policy::Direction::Inbound, pkt(), 0),
        policy::Action::Deny
    );
}
#[test]
fn firewall_update_is_atomic() {
    let mut f = firewall::Firewall::new();
    let r = policy::Rule {
        direction: policy::Direction::Inbound,
        protocol: Some(protocol::Protocol::Udp),
        source: None,
        destination: None,
        source_port: None,
        destination_port: Some(53),
        interface: None,
        action: policy::Action::Allow,
    };
    f.replace(&[r], policy::Action::Deny).unwrap();
    assert_eq!(
        f.evaluate(policy::Direction::Inbound, pkt(), 0),
        policy::Action::Allow
    );
    let g = f.generation();
    assert_eq!(
        f.replace(&[r; 65], policy::Action::Allow),
        Err(Error::TableFull)
    );
    assert_eq!(f.generation(), g);
}
#[test]
fn flow_state_machine_rejects_skipped_handshake() {
    let k = flow::FlowKey {
        source: pkt().source,
        destination: pkt().destination,
        source_port: 1,
        destination_port: 2,
        protocol: protocol::Protocol::Tcp,
        interface: 0,
    };
    let mut t = connection::ConnectionTable::new(5);
    t.insert(k, flow::FlowState::SynSent, 1).unwrap();
    assert_eq!(
        t.transition(k, flow::FlowState::Established, 2),
        Err(Error::InvalidState)
    );
}
#[test]
fn flow_expiration_removes_entries() {
    let k = flow::FlowKey {
        source: pkt().source,
        destination: pkt().destination,
        source_port: 1,
        destination_port: 2,
        protocol: protocol::Protocol::Udp,
        interface: 0,
    };
    let mut t = connection::ConnectionTable::new(5);
    t.insert(k, flow::FlowState::Datagram, 1).unwrap();
    assert_eq!(t.expire(6), 1);
    assert_eq!(t.len(), 0);
}
#[test]
fn token_bucket_enforces_rate() {
    let mut b = limiter::TokenBucket::new(2, 1, 0);
    assert!(b.allow(0, 2).is_ok());
    assert_eq!(b.allow(0, 1), Err(Error::RateLimited));
    assert!(b.allow(1, 1).is_ok());
}
#[test]
fn event_queue_is_bounded() {
    let mut q = event::EventQueue::new();
    for i in 0..65 {
        q.push(event::SecurityEvent {
            kind: event::ThreatKind::PolicyViolation,
            severity: 1,
            source: [0; 16],
            tick: i,
            count: 1,
        })
    }
    assert_eq!(q.len(), 64);
    assert_eq!(q.dropped(), 1);
}
#[test]
fn dns_name_pointer_requires_second_byte() {
    assert_eq!(dns::name_end(&[0xc0], 0), Err(Error::Truncated));
}
#[test]
fn ipv6_rejects_short_packet() {
    assert_eq!(ipv6::parse(&[0x60; 39]), Err(Error::Truncated));
}
#[test]
fn detection_flags_malformed_flood() {
    let c = detection::Counters {
        malformed: 16,
        denied: 0,
        rate_limited: 0,
        failed_connections: 0,
    };
    assert_eq!(
        detection::classify(c),
        Some((
            event::ThreatKind::MalformedTraffic,
            detection::Severity::Critical
        ))
    );
}

#[test]
fn ipv4_icmp_header_is_validated() {
    let mut b = [0u8; 24];
    b[0] = 0x45;
    b[3] = 24;
    b[8] = 64;
    b[9] = 1;
    b[20] = 8;
    assert_eq!(parse_packet(&b).unwrap().protocol, protocol::Protocol::Icmp);
}
#[test]
fn ipv6_icmp_header_is_validated() {
    let mut b = [0u8; 44];
    b[0] = 0x60;
    b[5] = 4;
    b[6] = 58;
    b[7] = 64;
    b[40] = 128;
    assert_eq!(
        parse_packet(&b).unwrap().protocol,
        protocol::Protocol::IcmpV6
    );
}

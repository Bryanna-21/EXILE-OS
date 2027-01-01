//! Ethernet II frame validation at the Nebula network boundary.
//!
//! The parser is deliberately allocation-free and does not claim that a NIC is operational.
//! Hardware drivers must deliver complete frames without the optional FCS and must enforce
//! their DMA-buffer bounds before calling this parser.
pub const ETHERNET_HEADER_LEN: usize = 14;
pub const VLAN_HEADER_LEN: usize = 4;
pub const MAX_ETHERNET_FRAME_LEN: usize = 1522;
pub const ETHERTYPE_IPV4: u16 = 0x0800;
pub const ETHERTYPE_ARP: u16 = 0x0806;
pub const ETHERTYPE_IPV6: u16 = 0x86DD;
pub const ETHERTYPE_VLAN: u16 = 0x8100;
pub const ETHERTYPE_PROVIDER_VLAN: u16 = 0x88A8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EthernetError {
    Truncated,
    FrameTooLarge,
    NestedVlanUnsupported,
    InvalidVlanTag,
    UnsupportedLengthFrame,
    UnsupportedArpFormat,
    UnsupportedArpOperation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EthernetFrame<'a> {
    pub destination: [u8; 6],
    pub source: [u8; 6],
    /// Final payload protocol after removing an optional 802.1Q tag.
    pub ether_type: u16,
    /// VLAN identifier, when one 802.1Q or provider tag is present.
    pub vlan_id: Option<u16>,
    /// Offset of the network-layer payload from the beginning of the frame.
    pub header_len: usize,
    pub payload: &'a [u8],
}

impl EthernetFrame<'_> {
    pub fn is_broadcast(&self) -> bool {
        self.destination == [0xff; 6]
    }

    pub const fn is_multicast(&self) -> bool {
        self.destination[0] & 1 != 0
    }
}

/// Parse an Ethernet II frame with at most one VLAN tag.
///
/// The supplied slice must exclude the Ethernet FCS. Length/type values below 0x0600 are
/// rejected because this boundary supports Ethernet II, not IEEE 802.3 length framing.
pub fn parse(frame: &[u8]) -> Result<EthernetFrame<'_>, EthernetError> {
    if frame.len() < ETHERNET_HEADER_LEN {
        return Err(EthernetError::Truncated);
    }
    if frame.len() > MAX_ETHERNET_FRAME_LEN {
        return Err(EthernetError::FrameTooLarge);
    }

    let destination = frame[0..6].try_into().expect("six-byte destination");
    let source = frame[6..12].try_into().expect("six-byte source");
    let mut ether_type = u16::from_be_bytes([frame[12], frame[13]]);
    let mut header_len = ETHERNET_HEADER_LEN;
    let mut vlan_id = None;

    if ether_type == ETHERTYPE_VLAN || ether_type == ETHERTYPE_PROVIDER_VLAN {
        if frame.len() < ETHERNET_HEADER_LEN + VLAN_HEADER_LEN {
            return Err(EthernetError::Truncated);
        }
        let tci = u16::from_be_bytes([frame[14], frame[15]]);
        if tci & 0x0fff == 0x0fff {
            return Err(EthernetError::InvalidVlanTag);
        }
        vlan_id = Some(tci & 0x0fff);
        ether_type = u16::from_be_bytes([frame[16], frame[17]]);
        header_len += VLAN_HEADER_LEN;
        if ether_type == ETHERTYPE_VLAN || ether_type == ETHERTYPE_PROVIDER_VLAN {
            return Err(EthernetError::NestedVlanUnsupported);
        }
    }

    if ether_type < 0x0600 {
        return Err(EthernetError::UnsupportedLengthFrame);
    }

    Ok(EthernetFrame {
        destination,
        source,
        ether_type,
        vlan_id,
        header_len,
        payload: &frame[header_len..],
    })
}

pub const ARP_PACKET_LEN: usize = 28;
pub const ARP_HARDWARE_ETHERNET: u16 = 1;
pub const ARP_PROTOCOL_IPV4: u16 = ETHERTYPE_IPV4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArpPacket {
    pub operation: u16,
    pub sender_mac: [u8; 6],
    pub sender_ipv4: [u8; 4],
    pub target_mac: [u8; 6],
    pub target_ipv4: [u8; 4],
}

/// Parse the Ethernet/IPv4 ARP format (RFC 826) without allocating or trusting wire lengths.
pub fn parse_arp(bytes: &[u8]) -> Result<ArpPacket, EthernetError> {
    if bytes.len() < ARP_PACKET_LEN {
        return Err(EthernetError::Truncated);
    }
    let hardware = u16::from_be_bytes([bytes[0], bytes[1]]);
    let protocol = u16::from_be_bytes([bytes[2], bytes[3]]);
    if hardware != ARP_HARDWARE_ETHERNET
        || protocol != ARP_PROTOCOL_IPV4
        || bytes[4] != 6
        || bytes[5] != 4
    {
        return Err(EthernetError::UnsupportedArpFormat);
    }
    let operation = u16::from_be_bytes([bytes[6], bytes[7]]);
    if operation != 1 && operation != 2 {
        return Err(EthernetError::UnsupportedArpOperation);
    }
    Ok(ArpPacket {
        operation,
        sender_mac: bytes[8..14].try_into().expect("six-byte sender MAC"),
        sender_ipv4: bytes[14..18].try_into().expect("four-byte sender IPv4"),
        target_mac: bytes[18..24].try_into().expect("six-byte target MAC"),
        target_ipv4: bytes[24..28].try_into().expect("four-byte target IPv4"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ether_type: u16, payload: &[u8]) -> std::vec::Vec<u8> {
        let mut bytes = std::vec::Vec::new();
        bytes.extend_from_slice(&[0xff; 6]);
        bytes.extend_from_slice(&[0x02, 0, 0, 0, 0, 1]);
        bytes.extend_from_slice(&ether_type.to_be_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }

    #[test]
    fn parses_ethernet_ipv4_frame_without_copying_payload() {
        let bytes = frame(ETHERTYPE_IPV4, &[1, 2, 3, 4]);
        let parsed = parse(&bytes).unwrap();
        assert_eq!(parsed.destination, [0xff; 6]);
        assert_eq!(parsed.ether_type, ETHERTYPE_IPV4);
        assert_eq!(parsed.vlan_id, None);
        assert_eq!(parsed.header_len, ETHERNET_HEADER_LEN);
        assert_eq!(parsed.payload, &[1, 2, 3, 4]);
        assert!(parsed.is_broadcast());
        assert!(parsed.is_multicast());
    }

    #[test]
    fn parses_single_vlan_tag_and_preserves_payload() {
        let mut bytes = frame(ETHERTYPE_VLAN, &[0, 42, 0x08, 0x00, 9, 8]);
        let parsed = parse(&bytes).unwrap();
        assert_eq!(parsed.vlan_id, Some(42));
        assert_eq!(parsed.ether_type, ETHERTYPE_IPV4);
        assert_eq!(parsed.header_len, ETHERNET_HEADER_LEN + VLAN_HEADER_LEN);
        assert_eq!(parsed.payload, &[9, 8]);
        bytes[15] = 0xff;
        assert_eq!(parse(&bytes), Err(EthernetError::InvalidVlanTag));
    }

    #[test]
    fn rejects_truncated_oversized_and_nested_frames() {
        assert_eq!(parse(&[0; 13]), Err(EthernetError::Truncated));
        assert_eq!(
            parse(&[0; MAX_ETHERNET_FRAME_LEN + 1]),
            Err(EthernetError::FrameTooLarge)
        );
        let nested = frame(ETHERTYPE_VLAN, &[0, 1, 0x81, 0x00]);
        assert_eq!(parse(&nested), Err(EthernetError::NestedVlanUnsupported));
    }

    #[test]
    fn parses_ethernet_ipv4_arp_request_and_rejects_bad_formats() {
        let bytes = [
            0, 1, 0x08, 0, 6, 4, 0, 1, 0x02, 0, 0, 0, 0, 1, 192, 168, 1, 10, 0, 0, 0, 0, 0, 0, 192,
            168, 1, 1,
        ];
        let arp = parse_arp(&bytes).unwrap();
        assert_eq!(arp.operation, 1);
        assert_eq!(arp.sender_mac, [0x02, 0, 0, 0, 0, 1]);
        assert_eq!(arp.sender_ipv4, [192, 168, 1, 10]);
        assert_eq!(arp.target_ipv4, [192, 168, 1, 1]);

        let mut unsupported = bytes;
        unsupported[5] = 16;
        assert_eq!(
            parse_arp(&unsupported),
            Err(EthernetError::UnsupportedArpFormat)
        );
        let mut invalid_operation = bytes;
        invalid_operation[7] = 3;
        assert_eq!(
            parse_arp(&invalid_operation),
            Err(EthernetError::UnsupportedArpOperation)
        );
        assert_eq!(parse_arp(&bytes[..27]), Err(EthernetError::Truncated));
    }

    #[test]
    fn rejects_length_framing_at_ethernet_ii_boundary() {
        let bytes = frame(1500, &[]);
        assert_eq!(parse(&bytes), Err(EthernetError::UnsupportedLengthFrame));
    }
}

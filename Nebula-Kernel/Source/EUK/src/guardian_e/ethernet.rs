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
    fn rejects_length_framing_at_ethernet_ii_boundary() {
        let bytes = frame(1500, &[]);
        assert_eq!(parse(&bytes), Err(EthernetError::UnsupportedLengthFrame));
    }
}

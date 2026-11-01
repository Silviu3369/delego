//! Where an address is (security.md §9). Locality comes from the address, never from a name.

use delego_domain::Locality;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Why an address may not be connected to at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Link-local, which includes cloud metadata addresses such as 169.254.169.254.
    LinkLocal,
    Unspecified,
    Multicast,
    Broadcast,
}

impl Refused {
    pub fn as_str(self) -> &'static str {
        match self {
            Refused::LinkLocal => "link-local address",
            Refused::Unspecified => "unspecified address",
            Refused::Multicast => "multicast address",
            Refused::Broadcast => "broadcast address",
        }
    }
}

/// IPv4-mapped IPv6 (`::ffff:a.b.c.d`) is the IPv4 address it carries.
fn normalised(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        v4 => v4,
    }
}

fn in_v4(ip: Ipv4Addr, network: [u8; 4], prefix: u32) -> bool {
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    u32::from(ip) & mask == u32::from(Ipv4Addr::from(network)) & mask
}

fn in_v6(ip: Ipv6Addr, network: u128, prefix: u32) -> bool {
    let mask = if prefix == 0 {
        0
    } else {
        u128::MAX << (128 - prefix)
    };
    u128::from(ip) & mask == network & mask
}

/// The locality of `ip`, or why it is refused. Rows in the order of security.md §9.
pub fn classify(ip: IpAddr) -> Result<Locality, Refused> {
    match normalised(ip) {
        IpAddr::V4(v4) => {
            if in_v4(v4, [127, 0, 0, 0], 8) {
                Ok(Locality::Local)
            } else if in_v4(v4, [10, 0, 0, 0], 8)
                || in_v4(v4, [172, 16, 0, 0], 12)
                || in_v4(v4, [192, 168, 0, 0], 16)
            {
                Ok(Locality::Lan)
            } else if in_v4(v4, [169, 254, 0, 0], 16) {
                Err(Refused::LinkLocal)
            } else if v4.is_unspecified() {
                Err(Refused::Unspecified)
            } else if v4.is_multicast() {
                Err(Refused::Multicast)
            } else if v4.is_broadcast() {
                Err(Refused::Broadcast)
            } else {
                // Includes 100.64.0.0/10: shared address space (carrier-grade NAT, overlay VPNs)
                // cannot be told apart from someone else's machine.
                Ok(Locality::Remote)
            }
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                Ok(Locality::Local)
            } else if in_v6(v6, 0xfc00 << 112, 7) {
                Ok(Locality::Lan)
            } else if in_v6(v6, 0xfe80 << 112, 10) {
                Err(Refused::LinkLocal)
            } else if v6.is_unspecified() {
                Err(Refused::Unspecified)
            } else if v6.is_multicast() {
                Err(Refused::Multicast)
            } else {
                Ok(Locality::Remote)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Locality::{Lan, Local, Remote};

    /// The table of security.md §9, one row per range edge.
    #[test]
    fn every_row_of_the_address_table() {
        let cases: &[(&str, Result<Locality, Refused>)] = &[
            ("127.0.0.1", Ok(Local)),
            ("127.255.255.254", Ok(Local)),
            ("::1", Ok(Local)),
            ("::ffff:127.0.0.1", Ok(Local)),
            ("10.0.0.1", Ok(Lan)),
            ("10.255.255.255", Ok(Lan)),
            ("172.16.0.1", Ok(Lan)),
            ("172.31.255.255", Ok(Lan)),
            ("172.15.255.255", Ok(Remote)),
            ("172.32.0.0", Ok(Remote)),
            ("192.168.1.10", Ok(Lan)),
            ("192.169.0.1", Ok(Remote)),
            ("fc00::1", Ok(Lan)),
            ("fd12:3456::1", Ok(Lan)),
            ("::ffff:192.168.1.10", Ok(Lan)),
            ("100.64.0.1", Ok(Remote)),
            ("100.127.255.255", Ok(Remote)),
            ("169.254.169.254", Err(Refused::LinkLocal)),
            ("169.254.0.1", Err(Refused::LinkLocal)),
            ("::ffff:169.254.169.254", Err(Refused::LinkLocal)),
            ("fe80::1", Err(Refused::LinkLocal)),
            ("febf::1", Err(Refused::LinkLocal)),
            ("0.0.0.0", Err(Refused::Unspecified)),
            ("::", Err(Refused::Unspecified)),
            ("224.0.0.1", Err(Refused::Multicast)),
            ("ff02::1", Err(Refused::Multicast)),
            ("255.255.255.255", Err(Refused::Broadcast)),
            ("8.8.8.8", Ok(Remote)),
            ("203.0.113.5", Ok(Remote)),
            ("2001:4860:4860::8888", Ok(Remote)),
            ("fec0::1", Ok(Remote)),
        ];
        for (text, expected) in cases {
            let ip: IpAddr = text.parse().expect("address");
            assert_eq!(classify(ip), *expected, "{text}");
        }
    }
}

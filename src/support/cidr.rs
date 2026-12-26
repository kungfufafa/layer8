use std::net::IpAddr;
use std::str::FromStr;

/// A range of IP addresses, such as `192.0.2.0/24`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cidr {
    network: IpAddr,
    prefix: u32,
}

#[derive(Debug, PartialEq, thiserror::Error)]
#[error("not a valid CIDR")]
pub struct InvalidCidr;

impl Cidr {
    pub fn contains(self, address: IpAddr) -> bool {
        match (self.network, address) {
            (IpAddr::V4(network), IpAddr::V4(address)) => {
                let mask = u32::MAX.checked_shl(32 - self.prefix).unwrap_or(0);

                network.to_bits() & mask == address.to_bits() & mask
            }
            (IpAddr::V6(network), IpAddr::V6(address)) => {
                let mask = u128::MAX.checked_shl(128 - self.prefix).unwrap_or(0);

                network.to_bits() & mask == address.to_bits() & mask
            }
            _ => false,
        }
    }

    /// Whether the two ranges share any address. Ranges are either apart or one lies inside the other.
    pub fn overlaps(self, other: Self) -> bool {
        self.contains(other.network) || other.contains(self.network)
    }

    /// Whether the two ranges are the same, however each of them was written down.
    pub fn is_same_range(self, other: Self) -> bool {
        self.prefix == other.prefix && self.overlaps(other)
    }
}

impl FromStr for Cidr {
    type Err = InvalidCidr;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (network, prefix) = text.split_once('/').ok_or(InvalidCidr)?;
        let network: IpAddr = network.parse().map_err(|_| InvalidCidr)?;
        let prefix: u32 = prefix.parse().map_err(|_| InvalidCidr)?;
        let longest = if network.is_ipv4() { 32 } else { 128 };

        if prefix > longest {
            return Err(InvalidCidr);
        }

        Ok(Self { network, prefix })
    }
}

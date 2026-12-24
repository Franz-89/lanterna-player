//! The network interfaces of this Mac that a TV or a phone can be behind.

use super::*;
use lc::cast::interfaces::{home_networks, interfaces};

/// `en0`, `en1`...: the names macOS gives to Ethernet, Wi-Fi, Thunderbolt and USB network adapters. The virtual
/// machine bridges, VPNs (`utun`), AirDrop (`awdl`) and the like have other names.
fn is_ethernet_name(name: &str) -> bool {
    name.strip_prefix("en")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `(address, prefix length)` of every private IPv4 address of an Ethernet or Wi-Fi interface that is up, in
/// the order the system lists them.
pub(crate) fn local_networks() -> Vec<(Ipv4Addr, u8)> {
    home_networks(&interfaces(), is_ethernet_name)
}

/// The addresses to search for TVs from.
pub(super) fn search_addresses() -> Vec<Ipv4Addr> {
    local_networks().into_iter().map(|(ip, _)| ip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ethernet_and_wifi_names_count() {
        for name in ["en0", "en7", "en12"] {
            assert!(is_ethernet_name(name), "{name}");
        }
        for name in ["en", "en0x", "utun4", "bridge100", "vmnet8", "awdl0", "lo0"] {
            assert!(!is_ethernet_name(name), "{name}");
        }
    }

    #[test]
    fn this_mac_lists_its_networks_without_failing() {
        for (address, prefix) in local_networks() {
            assert!(address.is_private());
            assert!((1..=32).contains(&prefix), "{address}/{prefix}");
        }
    }
}

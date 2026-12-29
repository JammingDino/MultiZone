//! Being findable on the LAN: the interface list, and the mDNS advertisement.
//!
//! Two halves of the same goal — nobody should have to type an IP address.
//!
//! The interface list is what the desktop offers when the user turns the LAN
//! bind on, because "bind to the network" is not one choice on a machine with a
//! Wi-Fi adapter, an Ethernet port, a VPN and three virtual switches. Binding
//! `0.0.0.0` would make that question go away by answering it in the widest
//! possible way, which is exactly the wrong default for a switch whose whole
//! purpose is to be an informed decision.
//!
//! The advertisement is what stops the address mattering at all. Phones move
//! between networks and DHCP moves addresses; a client that only knows an IP is
//! one router reboot from useless. Manual host entry stays as the fallback,
//! because mDNS is blocked or broken on more networks than anyone expects.

use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr};

/// The mDNS service type. `_multizone._tcp` rather than piggybacking on
/// `_http._tcp`: a client browsing for this app should find this app, not every
/// web server on the network including the ones that are also this app.
pub const SERVICE_TYPE: &str = "_multizone._tcp.local.";

/// One address the API could bind to, as the Settings picker shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NetworkInterface {
    /// The OS's name for it — `Wi-Fi`, `en0`, `eth0`.
    pub name: String,
    pub address: String,
    /// True for `127.0.0.1`. Kept in the list rather than filtered out, because
    /// loopback is the safe answer and should be visible as a choice rather
    /// than only reachable by turning the whole feature off.
    pub loopback: bool,
    /// True for the RFC1918 ranges and IPv4 link-local. A private address is
    /// the expected case for a home LAN; a public one on a laptop's interface
    /// means the app would be exposed to the internet, and the UI says so.
    pub private: bool,
}

/// Every IPv4 address this machine currently has.
///
/// IPv4 only, deliberately. The address is shown to a person, typed into a
/// phone as a fallback, and put in a QR — and a link-local IPv6 address with a
/// zone index is none of those things. mDNS covers the case where the address
/// is inconvenient, which is the case IPv6 would have been used to fix.
pub fn interfaces() -> Vec<NetworkInterface> {
    let mut out: Vec<NetworkInterface> = match if_addrs::get_if_addrs() {
        Ok(addrs) => addrs
            .into_iter()
            .filter_map(|iface| match iface.addr.ip() {
                IpAddr::V4(v4) => Some(NetworkInterface {
                    // `utun4` says nothing to a person; this one is their tailnet.
                    name: if is_tailscale(v4) { format!("Tailscale ({})", iface.name) } else { iface.name },
                    address: v4.to_string(),
                    loopback: v4.is_loopback(),
                    private: is_private(v4),
                }),
                IpAddr::V6(_) => None,
            })
            .collect(),
        Err(e) => {
            tracing::warn!("could not enumerate network interfaces: {e}");
            Vec::new()
        }
    };

    // Loopback first: it is the safe answer and the current behaviour, and a
    // list that opens on the choice that puts the app on the network is a list
    // that has made the decision for the user.
    out.sort_by_key(place);
    out.dedup_by(|a, b| a.address == b.address);

    if out.is_empty() {
        out.push(NetworkInterface {
            name: "loopback".into(),
            address: "127.0.0.1".into(),
            loopback: true,
            private: true,
        });
    }
    out
}

/// Where an address stands in the list; the first after loopback is the one used when none was picked. One an adapter gave
/// itself (169.254) stands behind the rest: no phone reaches it, and as text it came before 192.168.
fn place(i: &NetworkInterface) -> (bool, bool, bool, String) {
    (!i.loopback, !i.private, i.address.starts_with("169.254."), i.address.clone())
}

/// RFC1918 plus IPv4 link-local (169.254/16), which is what a machine gives
/// itself when DHCP has not answered, plus Tailscale's 100.64/10: only the
/// user's own devices reach it, so it is not "on the internet".
fn is_private(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback() || ip.is_link_local() || is_tailscale(ip)
}

/// The shared address space (100.64.0.0/10) Tailscale hands out.
fn is_tailscale(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// A phone's own addresses on networks its owner's computer can be on, the likeliest first: private before public, Wi-Fi
/// before the rest (a hotspot, a cable). Mobile data often has a private address too, so it goes by the interface's name:
/// one not known here, mobile data and a VPN among them, is left out, and so is the shared range of carriers and Tailscale.
#[cfg(any(mobile, test))]
pub fn home_networks(mine: impl IntoIterator<Item = (String, Ipv4Addr)>) -> Vec<Ipv4Addr> {
    let place = |name: &str, ip: &Ipv4Addr| {
        let kind = ["wlan", "wifi", "swlan", "mlan", "en", "eth", "ap", "softap", "bridge", "br", "rndis", "usb"].iter().position(|k| name.trim_end_matches(|c: char| c.is_ascii_digit()) == *k)?;
        Some((!ip.is_private(), kind))
    };
    let mut out: Vec<_> = mine
        .into_iter()
        .filter(|(_, ip)| !ip.is_loopback() && !ip.is_link_local() && !is_tailscale(*ip))
        .filter_map(|(name, ip)| Some((place(&name, &ip)?, ip)))
        .collect();
    out.sort();
    let mut seen = std::collections::HashSet::new();
    out.into_iter().map(|(_, ip)| ip).filter(|ip| seen.insert(ip.octets()[..3].to_vec())).collect()
}

/// The best guess at the address a phone on the same network should use.
///
/// Used to pre-select the picker and to fill the QR. A private, non-loopback
/// address is what a home LAN looks like; falling back to loopback is honest
/// rather than helpful, and the UI treats "the only address is loopback" as the
/// reason it cannot offer a LAN bind.
pub fn best_lan_address() -> Option<String> {
    interfaces()
        .into_iter()
        .find(|i| !i.loopback && i.private)
        .map(|i| i.address)
}

/// A running mDNS advertisement. Dropping it withdraws the record.
pub struct Advertisement {
    daemon: mdns_sd::ServiceDaemon,
    fullname: String,
}

impl Advertisement {
    /// Advertise this desktop at `address:port`.
    ///
    /// Failure is returned rather than swallowed so the Settings panel can say
    /// that discovery is not working — but the caller treats it as a
    /// degradation, not a failed bind: mDNS being blocked is common, and it
    /// must not be the reason a phone that already knows the address cannot
    /// connect.
    pub fn start(
        machine: &str,
        host: &str,
        address: Ipv4Addr,
        port: u16,
        version: &str,
    ) -> crate::error::AppResult<Self> {
        use crate::error::AppError;

        let daemon = mdns_sd::ServiceDaemon::new()
            .map_err(|e| AppError::Other(format!("mDNS daemon: {e}")))?;

        // The instance name is what a browsing client lists, so it is the
        // machine's name and not the app's — with two of these on a network,
        // "MultiZone" twice is not a choice anyone can make.
        let instance = instance_name(machine);
        let host = format!("{host}.local.");

        let mut props = std::collections::HashMap::new();
        props.insert("version".to_string(), version.to_string());
        // So a client can tell a build that knows about pairing from one that
        // does not, without having to try pairing against it to find out.
        props.insert("pairing".to_string(), "1".to_string());

        let info = mdns_sd::ServiceInfo::new(
            SERVICE_TYPE,
            &instance,
            &host,
            IpAddr::V4(address),
            port,
            Some(props),
        )
        .map_err(|e| AppError::Other(format!("mDNS service info: {e}")))?;

        let fullname = info.get_fullname().to_string();
        daemon
            .register(info)
            .map_err(|e| AppError::Other(format!("mDNS register: {e}")))?;
        tracing::info!("advertising {fullname} at {address}:{port}");
        Ok(Advertisement { daemon, fullname })
    }
}

impl Drop for Advertisement {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

/// What a browsing device lists: `Levis-Mac.local` is "Levis-Mac" to a person.
fn instance_name(machine: &str) -> String {
    sanitize_instance(machine.trim().trim_end_matches(".local"))
}

/// mDNS instance names may not contain a dot — it is the label separator, and a
/// hostname like `levi-pc.home` would otherwise produce a record nothing can
/// resolve.
pub(crate) fn sanitize_instance(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| if c == '.' || c.is_control() { '-' } else { c })
        .take(40)
        .collect();
    if cleaned.is_empty() {
        "MultiZone".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tailscale_address_is_private_and_the_internet_is_not() {
        for (ip, private) in [("100.67.1.2", true), ("100.127.255.1", true), ("100.63.0.1", false), ("100.128.0.1", false), ("8.8.8.8", false)] {
            assert_eq!(is_private(ip.parse().unwrap()), private, "{ip}");
        }
    }

    #[test]
    fn a_phone_looks_for_the_computer_at_home_and_never_among_a_carriers_or_a_vpns_addresses() {
        let look = |mine: &[(&str, &str)]| home_networks(mine.iter().map(|(n, a)| (n.to_string(), a.parse().unwrap()))).iter().map(|a| a.to_string()).collect::<Vec<_>>();
        // As Android lists them: mobile data and Tailscale before Wi-Fi.
        assert_eq!(look(&[("lo", "127.0.0.1"), ("rmnet_data0", "10.20.30.40"), ("v4-rmnet_data1", "192.0.0.4"), ("tun0", "100.90.1.2"), ("wlan0", "192.168.1.23")]), ["192.168.1.23"]);
        assert!(look(&[("rmnet_data0", "10.20.30.40"), ("ccmni1", "10.9.8.7"), ("pdp_ip0", "100.70.1.1"), ("tun0", "10.8.0.2"), ("utun3", "10.7.0.2"), ("wlan0", "169.254.7.7"), ("wlan1", "100.80.1.1")]).is_empty());
        // A hotspot of the phone's own beside Wi-Fi, a cable, and Wi-Fi with a public address (a campus).
        assert_eq!(look(&[("eth0", "10.0.0.5"), ("wlan0", "130.10.20.30"), ("ap0", "192.168.43.1"), ("wlan1", "172.16.4.4"), ("wlan2", "172.16.4.9")]), ["172.16.4.4", "10.0.0.5", "192.168.43.1", "130.10.20.30"]);
    }

    #[test]
    fn loopback_sorts_first_so_the_safe_choice_is_the_default() {
        let list = interfaces();
        assert!(!list.is_empty(), "there is always at least loopback");
        assert!(list[0].loopback, "the picker must not open on a network address");
    }

    #[test]
    fn an_address_an_adapter_gave_itself_is_not_the_one_a_phone_is_sent_to() {
        let mut l: Vec<_> = ["8.8.8.8", "169.254.10.2", "192.168.1.5", "127.0.0.1"].map(|a| {
            let ip: Ipv4Addr = a.parse().unwrap();
            NetworkInterface { name: a.into(), address: a.into(), loopback: ip.is_loopback(), private: is_private(ip) }
        }).into();
        l.sort_by_key(place);
        assert_eq!(l.iter().map(|i| i.address.as_str()).collect::<Vec<_>>(), ["127.0.0.1", "192.168.1.5", "169.254.10.2", "8.8.8.8"]);
    }

    #[test]
    fn every_reported_address_parses_as_ipv4() {
        for iface in interfaces() {
            assert!(
                iface.address.parse::<Ipv4Addr>().is_ok(),
                "not an IPv4 address: {}",
                iface.address
            );
        }
    }

    #[test]
    fn private_ranges_are_recognised() {
        assert!(is_private("192.168.1.5".parse().unwrap()));
        assert!(is_private("10.0.0.1".parse().unwrap()));
        assert!(is_private("172.16.4.4".parse().unwrap()));
        assert!(is_private("169.254.1.1".parse().unwrap()), "DHCP-less self-assignment");
        assert!(!is_private("8.8.8.8".parse().unwrap()));
    }

    /// A hostname with a dot in it produces an unresolvable record, and every
    /// Windows machine on a domain has one.
    #[test]
    fn an_instance_name_never_contains_a_dot() {
        assert_eq!(sanitize_instance("levi-pc.local"), "levi-pc-local");
        assert_eq!(sanitize_instance("   "), "MultiZone");
        assert_eq!(instance_name("Levis-Mac.local"), "Levis-Mac");
        assert_eq!(instance_name("levi-pc.home"), "levi-pc-home");
    }
}

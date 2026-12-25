//! Wake-on-LAN: the phone wakes its computer, and the computer says which MAC to wake.
//!
//! Works only on the same network (a UDP broadcast does not cross a router) and
//! only if Wake-on-LAN is enabled in the computer's firmware and network settings.

use crate::error::{AppError, AppResult};
use std::net::Ipv4Addr;

/// `aa:bb:cc:dd:ee:ff` (or `-` separated) into six bytes.
pub fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = s.trim().split(|c| c == ':' || c == '-').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut mac = [0u8; 6];
    for (i, p) in parts.iter().enumerate() {
        if p.len() != 2 {
            return None;
        }
        mac[i] = u8::from_str_radix(p, 16).ok()?;
    }
    Some(mac)
}

/// 6 x 0xFF, then the MAC 16 times: 102 bytes.
pub fn magic_packet(mac: [u8; 6]) -> Vec<u8> {
    let mut p = vec![0xFFu8; 6];
    for _ in 0..16 {
        p.extend_from_slice(&mac);
    }
    p
}

/// Broadcast a magic packet to UDP port 9.
pub async fn send_wake(mac: [u8; 6]) -> std::io::Result<()> {
    let sock = tokio::net::UdpSocket::bind("0.0.0.0:0").await?;
    sock.set_broadcast(true)?;
    sock.send_to(&magic_packet(mac), (Ipv4Addr::BROADCAST, 9)).await?;
    Ok(())
}

/// The MAC of the interface that carries `address` (the one the API is served on),
/// or of the first real LAN interface when the API is on all of them.
#[cfg(desktop)]
pub fn local_mac(address: Option<&str>) -> Option<String> {
    use std::net::IpAddr;
    let ifaces = if_addrs::get_if_addrs().ok()?;
    let wanted: Option<IpAddr> = address.and_then(|a| a.parse().ok()).filter(|ip: &IpAddr| !ip.is_unspecified());
    let iface = ifaces
        .iter()
        .find(|i| match (wanted, i.addr.ip()) {
            (Some(w), ip) => w == ip,
            (None, IpAddr::V4(v4)) => !v4.is_loopback() && !v4.is_link_local(),
            _ => false,
        })?;
    #[cfg(windows)]
    return mac_of(&iface.adapter_name);
    #[cfg(not(windows))]
    mac_of(&iface.name)
}

#[cfg(desktop)]
fn mac_of(name: &str) -> Option<String> {
    let text = if cfg!(target_os = "linux") {
        std::fs::read_to_string(format!("/sys/class/net/{name}/address")).ok()?
    } else if cfg!(target_os = "macos") {
        let out = std::process::Command::new("ifconfig").arg(name).output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).to_string();
        s.lines().find_map(|l| l.trim().strip_prefix("ether ").map(|m| m.trim().to_string()))?
    } else {
        let out = crate::util::program::no_window(&mut std::process::Command::new("getmac")).args(["/fo", "csv", "/nh"]).output().ok()?;
        mac_line(&String::from_utf8_lossy(&out.stdout), name)?
    };
    parse_mac(&text).map(|m| m.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":"))
}

/// The address of `adapter` (its `{id}`) in what `getmac` lists, one line an adapter with the id in its second column.
/// A laptop has several (Wi-Fi, Bluetooth, virtual ones); when none is named so, the first.
#[cfg(desktop)]
fn mac_line(listed: &str, adapter: &str) -> Option<String> {
    let line = listed.lines().find(|l| !adapter.is_empty() && l.to_lowercase().contains(&adapter.to_lowercase())).or_else(|| listed.lines().find(|l| !l.trim().is_empty()))?;
    Some(line.split(',').next()?.trim().trim_matches('"').to_string())
}

#[cfg(not(desktop))]
pub fn local_mac(_address: Option<&str>) -> Option<String> {
    None
}

const MAC_TTL: std::time::Duration = std::time::Duration::from_secs(300);
type MacEntry = (Option<String>, Option<String>, std::time::Instant); // (bound address, mac, when read)
static MAC_CACHE: std::sync::Mutex<Option<MacEntry>> = std::sync::Mutex::new(None);

fn mac_entry_fresh(e: &MacEntry, address: Option<&str>, now: std::time::Instant) -> bool {
    e.0.as_deref() == address && now.duration_since(e.2) < MAC_TTL
}

/// [`local_mac`] without running `ifconfig` per request: read once off the async thread,
/// reused for a few minutes or until the bound address changes.
pub async fn local_mac_cached(address: Option<&str>) -> Option<String> {
    if let Some(e) = MAC_CACHE.lock().unwrap().as_ref() {
        if mac_entry_fresh(e, address, std::time::Instant::now()) {
            return e.1.clone();
        }
    }
    let addr = address.map(str::to_string);
    let a2 = addr.clone();
    let mac = tokio::task::spawn_blocking(move || local_mac(a2.as_deref())).await.ok().flatten();
    *MAC_CACHE.lock().unwrap() = Some((addr, mac.clone(), std::time::Instant::now()));
    mac
}

/// Wake the computer with this MAC. On the phone's own backend, not the computer's.
#[tauri::command(root = "crate")]
pub async fn wake_computer(mac: String) -> AppResult<bool> {
    let m = parse_mac(&mac).ok_or_else(|| AppError::Other(format!("not a MAC address: {mac}")))?;
    send_wake(m).await.map_err(|e| AppError::Other(format!("could not send the wake packet: {e}")))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_is_six_ff_then_the_mac_sixteen_times() {
        let mac = parse_mac("aa:bb:cc:dd:ee:01").unwrap();
        let p = magic_packet(mac);
        assert_eq!(p.len(), 102);
        assert!(p[..6].iter().all(|b| *b == 0xFF));
        for i in 0..16 {
            assert_eq!(&p[6 + i * 6..12 + i * 6], &mac);
        }
    }

    #[test]
    fn mac_cache_expires_and_follows_the_address() {
        let now = std::time::Instant::now();
        let e: MacEntry = (Some("192.168.1.3".into()), Some("aa:bb:cc:dd:ee:01".into()), now);
        assert!(mac_entry_fresh(&e, Some("192.168.1.3"), now));
        assert!(!mac_entry_fresh(&e, Some("10.0.0.2"), now));
        assert!(!mac_entry_fresh(&e, Some("192.168.1.3"), now + MAC_TTL));
    }

    #[test]
    fn the_adapter_the_app_is_reached_on_is_the_one_to_wake() {
        let listed = "\r\n\"AA-AA-AA-AA-AA-01\",\"Media disconnected\"\r\n\"AA-AA-AA-AA-AA-02\",\"\\Device\\Tcpip_{4D36E972-E325-11CE-BFC1-08002BE10318}\"\r\n";
        assert_eq!(mac_line(listed, "{4d36e972-e325-11ce-bfc1-08002be10318}").as_deref(), Some("AA-AA-AA-AA-AA-02"));
        assert_eq!(mac_line(listed, "").as_deref(), Some("AA-AA-AA-AA-AA-01"));
        assert_eq!(mac_line("", "x"), None);
    }

    #[test]
    fn mac_parsing_refuses_junk() {
        assert!(parse_mac("AA-BB-CC-DD-EE-01").is_some());
        assert!(parse_mac("aa:bb:cc").is_none());
        assert!(parse_mac("zz:bb:cc:dd:ee:01").is_none());
    }
}

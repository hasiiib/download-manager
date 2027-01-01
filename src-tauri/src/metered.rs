//! Tells mobile data (a SIM card or a phone's hotspot) from ordinary networks.

use std::net::{IpAddr, UdpSocket};

/// This computer's address on the way to the internet. Sends nothing.
pub fn local_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("1.1.1.1:443").ok()?;
    socket.local_addr().ok().map(|address| address.ip()).filter(|ip| !ip.is_unspecified())
}

/// Whether the connection in use is mobile data or marked as metered.
pub fn is_metered() -> bool {
    // What the user or the system says about the network comes first.
    if let Some(metered) = system_says() { return metered; }
    local_address().is_some_and(|ip| is_phone_hotspot(ip) || announced_by_phone(ip))
}

/// Addresses that iPhones, and Android phones before Android 11, hand out.
fn is_phone_hotspot(ip: IpAddr) -> bool {
    let IpAddr::V4(ip) = ip else { return false };
    matches!(ip.octets(), [172, 20, 10, 0..=15] | [192, 168, 43, _])
}

/// NetworkManager knows modems and Android hotspots, and the "metered" switch in the network settings.
#[cfg(target_os = "linux")]
fn system_says() -> Option<bool> {
    use gtk::{gio, glib::{prelude::ToVariant, Variant}};
    let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()?;
    let answer = bus.call_sync(Some("org.freedesktop.NetworkManager"), "/org/freedesktop/NetworkManager", "org.freedesktop.DBus.Properties", "Get",
        Some(&("org.freedesktop.NetworkManager", "Metered").to_variant()), None, gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE).ok()?;
    let (value,) = answer.get::<(Variant,)>()?;
    from_network_manager(value.get::<u32>()?)
}

/// 1 and 2 are the user's choice, 3 is a guess that it is metered. The guess
/// that it isn't (4) misses iPhones, so that one is looked at again.
#[cfg(target_os = "linux")]
fn from_network_manager(value: u32) -> Option<bool> {
    match value { 1 | 3 => Some(true), 2 => Some(false), _ => None }
}

/// Windows knows SIM cards and the "metered connection" switch in its settings.
#[cfg(windows)]
fn system_says() -> Option<bool> {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    let cost = NetworkInformation::GetInternetConnectionProfile().ok()?.GetConnectionCost().ok()?.NetworkCostType().ok()?;
    (cost == NetworkCostType::Fixed || cost == NetworkCostType::Variable).then_some(true)
}

#[cfg(target_os = "macos")]
fn system_says() -> Option<bool> { None }

/// Android hotspots say so when they hand out an address.
#[cfg(any(windows, target_os = "macos", test))]
fn has_phone_mark(answer: &[u8]) -> bool {
    const MARK: &[u8] = b"ANDROID_METERED";
    if answer.windows(MARK.len()).any(|part| part == MARK) { return true; }
    // macOS may print it as hexadecimal numbers.
    let text: String = String::from_utf8_lossy(answer).chars().filter(|letter| !letter.is_whitespace()).collect::<String>().to_ascii_lowercase();
    text.contains("414e44524f4944")
}

#[cfg(windows)]
fn announced_by_phone(ip: IpAddr) -> bool {
    let Ok(interfaces) = windows_registry::LOCAL_MACHINE.open(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces") else { return false };
    let Ok(names) = interfaces.keys() else { return false };
    names.filter_map(|name| interfaces.open(name).ok())
        .filter(|interface| interface.get_string("DhcpIPAddress").is_ok_and(|address| address == ip.to_string()))
        .any(|interface| interface.get_value("DhcpInterfaceOptions").is_ok_and(|options| has_phone_mark(&options)))
}

#[cfg(target_os = "macos")]
fn announced_by_phone(_ip: IpAddr) -> bool {
    use crate::util::hidden_command;
    let Ok(route) = hidden_command("/sbin/route").args(["-n", "get", "1.1.1.1"]).output() else { return false };
    let route = String::from_utf8_lossy(&route.stdout).into_owned();
    let Some(interface) = route.lines().find_map(|line| line.trim().strip_prefix("interface:")) else { return false };
    hidden_command("/usr/sbin/ipconfig").args(["getpacket", interface.trim()]).output().is_ok_and(|answer| has_phone_mark(&answer.stdout))
}

#[cfg(target_os = "linux")]
fn announced_by_phone(_ip: IpAddr) -> bool { false }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_hotspots_are_recognised() {
        for ip in ["172.20.10.2", "192.168.43.120"] { assert!(is_phone_hotspot(ip.parse().unwrap()), "{ip}"); }
        for ip in ["192.168.0.5", "192.168.1.43", "172.20.11.2", "10.0.0.2", "::1"] { assert!(!is_phone_hotspot(ip.parse().unwrap()), "{ip}"); }
        assert!(has_phone_mark(b"\x2b\x0fANDROID_METERED\xff"));
        assert!(has_phone_mark(b"vendor_specific (opaque): \n0000  41 4e 44 52 4f 49 44 5f  4d 45 54 45 52 45 44"));
        assert!(!has_phone_mark(b"router (ip_mult): {192.168.0.1}"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_network_settings_decide_first() {
        assert_eq!([0, 1, 2, 3, 4].map(from_network_manager), [None, Some(true), Some(false), Some(true), None]);
    }
}

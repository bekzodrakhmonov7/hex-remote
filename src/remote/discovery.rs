//! Finding a Remote server on the local network: `hex serve` advertises
//! itself over mDNS/DNS-SD as `_hex._tcp`, and a device searching lists each
//! server it hears with the address to pair with
//! (`docs/research/local-network-discovery.md`). Discovery only suggests an
//! address: anyone on the network can advertise, so trust still comes from
//! Pairing's code and the pinned certificate. A typed address never needs
//! it; VPNs and Tailscale don't carry multicast.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

use color_eyre::eyre::{Result, WrapErr, eyre};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

use super::protocol::DEFAULT_PORT;

/// The DNS-SD service type every `hex serve` advertises.
pub(crate) const SERVICE_TYPE: &str = "_hex._tcp.local.";
/// The TXT key holding the server's name, which the instance name may have
/// had to shorten.
const NAME_KEY: &str = "name";
/// The TXT key holding the server's protocol version.
const PROTOCOL_KEY: &str = "protocol";
/// DNS labels hold 63 bytes; an instance name is one label.
const MAX_INSTANCE_BYTES: usize = 63;
const MAX_NAME_CHARS: usize = 64;

/// A Remote server heard on the local network.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Found {
    /// What the server calls itself.
    pub(crate) name: String,
    /// Where to pair with it, as a person would type it: its port only when
    /// not the default.
    pub(crate) address: String,
}

/// `hex serve`'s advertisement; dropping it withdraws it.
pub(crate) struct Advertisement {
    daemon: ServiceDaemon,
}

impl Drop for Advertisement {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// Advertises the server called `name` listening on `listen`. `None` when
/// it listens only on this computer, where no other device could reach it.
pub(crate) fn advertise(
    name: &str,
    listen: SocketAddr,
    protocol: u32,
) -> Option<Result<Advertisement>> {
    advertise_as(SERVICE_TYPE, name, listen, protocol)
}

fn advertise_as(
    service_type: &str,
    name: &str,
    listen: SocketAddr,
    protocol: u32,
) -> Option<Result<Advertisement>> {
    if listen.ip().is_loopback() {
        return None;
    }
    Some(start_advertising(service_type, name, listen, protocol))
}

fn start_advertising(
    service_type: &str,
    name: &str,
    listen: SocketAddr,
    protocol: u32,
) -> Result<Advertisement> {
    let daemon = daemon()?;
    let host = format!("{}.local.", host_label(name));
    // A server listening on every address follows this computer's addresses
    // as they change; one bound to a single address advertises only it.
    let addresses = if listen.ip().is_unspecified() {
        String::new()
    } else {
        listen.ip().to_string()
    };
    let properties = [
        (NAME_KEY, clip_chars(name, MAX_NAME_CHARS)),
        (PROTOCOL_KEY, protocol.to_string()),
    ];
    let info = ServiceInfo::new(
        service_type,
        &instance_name(name),
        &host,
        addresses.as_str(),
        listen.port(),
        &properties[..],
    )
    .map_err(|error| eyre!("{error}"))?;
    let info = if addresses.is_empty() {
        info.enable_addr_auto()
    } else {
        info
    };
    daemon
        .register(info)
        .map_err(|error| eyre!("{error}"))
        .wrap_err("couldn't advertise on the local network")?;
    Ok(Advertisement { daemon })
}

/// A search for Remote servers on the local network, for as long as it
/// lives.
pub(crate) struct Search {
    daemon: ServiceDaemon,
    service_type: String,
    found: Arc<Mutex<BTreeMap<String, Found>>>,
}

impl Search {
    /// The servers heard so far and still advertising, by name.
    pub(crate) fn servers(&self) -> Vec<Found> {
        let mut servers: Vec<Found> = lock(&self.found).values().cloned().collect();
        servers.sort();
        servers.dedup();
        servers
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        let _ = self.daemon.stop_browse(&self.service_type);
        let _ = self.daemon.shutdown();
    }
}

/// Starts searching; `changed` runs (on the search's own thread) whenever
/// the list of servers changes.
pub(crate) fn search(changed: impl Fn() + Send + 'static) -> Result<Search> {
    search_for(SERVICE_TYPE, changed)
}

fn search_for(service_type: &str, changed: impl Fn() + Send + 'static) -> Result<Search> {
    let daemon = daemon()?;
    let events = daemon
        .browse(service_type)
        .map_err(|error| eyre!("{error}"))
        .wrap_err("couldn't search the local network")?;
    let found = Arc::new(Mutex::new(BTreeMap::new()));
    std::thread::Builder::new()
        .name("hex-remote-search".into())
        .spawn({
            let found = found.clone();
            move || {
                while let Ok(event) = events.recv() {
                    if heard(&found, event) {
                        changed();
                    }
                }
            }
        })
        .wrap_err("couldn't search the local network")?;
    Ok(Search {
        daemon,
        service_type: service_type.to_owned(),
        found,
    })
}

/// Takes one browse event into `found`; true when the list changed.
fn heard(found: &Mutex<BTreeMap<String, Found>>, event: ServiceEvent) -> bool {
    match event {
        ServiceEvent::ServiceResolved(service) => {
            let instance = mdns_sd::instance_name_unescaped(&service.fullname);
            let server = found_server(
                &instance,
                service.get_property_val_str(NAME_KEY),
                service.addresses.iter().map(|ip| ip.to_ip_addr()),
                service.port,
            );
            let mut found = lock(found);
            let before = found.get(&service.fullname).cloned();
            match server {
                Some(server) => found.insert(service.fullname.clone(), server),
                None => found.remove(&service.fullname),
            };
            before != found.get(&service.fullname).cloned()
        }
        ServiceEvent::ServiceRemoved(_, fullname) => lock(found).remove(&fullname).is_some(),
        _ => false,
    }
}

/// The server one resolved advertisement names, reached at its most
/// reachable address: IPv4 on the network before IPv6, and link-local or
/// loopback last. `None` without an address.
fn found_server(
    instance: &str,
    name: Option<&str>,
    addresses: impl Iterator<Item = IpAddr>,
    port: u16,
) -> Option<Found> {
    let ip = addresses.min_by_key(|ip| (reach(ip), *ip))?;
    let address = match ip {
        _ if port == DEFAULT_PORT => ip.to_string(),
        IpAddr::V4(ip) => format!("{ip}:{port}"),
        IpAddr::V6(ip) => format!("[{ip}]:{port}"),
    };
    let name = name
        .map(readable)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| readable(instance));
    Some(Found { name, address })
}

/// A name anyone on the network could have sent, as it may show: no
/// control or direction-changing characters, trimmed and capped.
fn readable(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !is_direction_mark(*c))
        .collect();
    clip_chars(name.trim(), MAX_NAME_CHARS)
}

/// Unicode's bidirectional marks, embeddings, overrides, and isolates.
fn is_direction_mark(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{061c}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Lower is more reachable from another device.
fn reach(ip: &IpAddr) -> u8 {
    match ip {
        IpAddr::V4(ip) if ip.is_loopback() => 4,
        IpAddr::V4(ip) if ip.is_link_local() => 2,
        IpAddr::V4(_) => 0,
        IpAddr::V6(ip) if ip.is_loopback() => 5,
        IpAddr::V6(ip) if ip.is_unicast_link_local() => 3,
        IpAddr::V6(_) => 1,
    }
}

fn daemon() -> Result<ServiceDaemon> {
    ServiceDaemon::new()
        .map_err(|error| eyre!("{error}"))
        .wrap_err("couldn't open the local network's mDNS")
}

/// The server's name as one DNS-SD instance label.
fn instance_name(name: &str) -> String {
    let mut label = String::new();
    for character in name.trim().chars() {
        if label.len() + character.len_utf8() > MAX_INSTANCE_BYTES {
            break;
        }
        label.push(character);
    }
    if label.is_empty() {
        "Hex server".into()
    } else {
        label
    }
}

/// A host label from the server's name: letters, digits, and hyphens. The
/// advertisement carries its addresses, so the label only has to be valid.
fn host_label(name: &str) -> String {
    let label: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(MAX_INSTANCE_BYTES - "-hex".len())
        .collect();
    let label = label.trim_matches('-');
    if label.is_empty() {
        "hex-server".into()
    } else {
        format!("{label}-hex")
    }
}

fn clip_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::time::{Duration, Instant};

    use super::*;

    fn ips(list: &[&str]) -> impl Iterator<Item = IpAddr> {
        list.iter()
            .map(|ip| ip.parse().unwrap())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn a_server_is_offered_at_its_network_ipv4_address() {
        let found = found_server(
            "Studio",
            Some("Studio"),
            ips(&[
                "fe80::1",
                "127.0.0.1",
                "169.254.3.4",
                "fd00::7",
                "192.0.2.7",
            ]),
            DEFAULT_PORT,
        );
        assert_eq!(
            found,
            Some(Found {
                name: "Studio".into(),
                address: "192.0.2.7".into()
            }),
            "the default port goes unsaid, as a person would type it"
        );
        let found = found_server("Studio", None, ips(&["fe80::1", "fd00::7"]), 9000).unwrap();
        assert_eq!(found.address, "[fd00::7]:9000");
        assert_eq!(found.name, "Studio", "the instance names it without TXT");
        let found = found_server("Studio", None, ips(&["fd00::7"]), DEFAULT_PORT).unwrap();
        assert_eq!(found.address, "fd00::7");
    }

    #[test]
    fn an_advertisement_with_no_address_offers_nothing() {
        assert_eq!(found_server("Studio", None, ips(&[]), DEFAULT_PORT), None);
    }

    #[test]
    fn the_txt_name_wins_over_a_shortened_instance() {
        let long = "A".repeat(80);
        let found = found_server(&instance_name(&long), Some(&long), ips(&["192.0.2.7"]), 1);
        assert_eq!(found.unwrap().name, "A".repeat(MAX_NAME_CHARS));
        let found = found_server("Studio", Some("  "), ips(&["192.0.2.7"]), 1);
        assert_eq!(found.unwrap().name, "Studio");
    }

    #[test]
    fn an_advertised_name_shows_without_control_or_direction_characters() {
        let found = found_server(
            "Studio",
            Some("\u{202e}oiduts\u{202c}\n\tbox\u{7}"),
            ips(&["192.0.2.7"]),
            DEFAULT_PORT,
        );
        assert_eq!(found.unwrap().name, "oidutsbox");
        let found = found_server("Studio", Some("\u{2066}\u{200f}"), ips(&["192.0.2.7"]), 1);
        assert_eq!(found.unwrap().name, "Studio", "nothing readable left");
    }

    #[test]
    fn names_fit_dns_labels() {
        let name = "Studio's GPU box ✓".repeat(8);
        assert!(instance_name(&name).len() <= MAX_INSTANCE_BYTES);
        assert_eq!(instance_name("  "), "Hex server");
        assert_eq!(host_label("Studio's box"), "Studio-s-box-hex");
        assert_eq!(host_label("✓"), "hex-server");
        assert!(host_label(&name).len() <= MAX_INSTANCE_BYTES);
    }

    #[test]
    fn a_server_listening_only_here_is_not_advertised() {
        let here = SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT));
        assert!(advertise("Studio", here, 1).is_none());
        let here = SocketAddr::from((Ipv6Addr::LOCALHOST, DEFAULT_PORT));
        assert!(advertise("Studio", here, 1).is_none());
    }

    #[test]
    fn a_removed_server_leaves_the_list() {
        let found = Mutex::new(BTreeMap::new());
        lock(&found).insert(
            "Studio._hex._tcp.local.".to_owned(),
            Found {
                name: "Studio".into(),
                address: "192.0.2.7".into(),
            },
        );
        let removed =
            ServiceEvent::ServiceRemoved(SERVICE_TYPE.into(), "Studio._hex._tcp.local.".into());
        assert!(heard(&found, removed.clone()));
        assert!(lock(&found).is_empty());
        assert!(!heard(&found, removed), "nothing more to remove");
    }

    /// A real advertisement heard by a real search on this computer, under
    /// a service type of the test's own so no running `hex serve` answers.
    /// Skipped where this machine can't multicast at all.
    #[test]
    fn a_search_hears_an_advertising_server() {
        let service_type = format!("_hex-test-{}._tcp.local.", std::process::id() % 10_000);
        let listen = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 47_323));
        let Some(Ok(_advertisement)) = advertise_as(&service_type, "Studio", listen, 7) else {
            eprintln!("skipped: this machine can't advertise over mDNS");
            return;
        };
        let search = search_for(&service_type, || {}).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while search.servers().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let servers = search.servers();
        if servers.is_empty() {
            eprintln!("skipped: no multicast-capable interface answered");
            return;
        }
        assert_eq!(servers[0].name, "Studio");
        assert!(
            servers[0].address.ends_with(":47323"),
            "{:?}",
            servers[0].address
        );
    }
}

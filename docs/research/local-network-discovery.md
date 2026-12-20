# Local network discovery for `hex serve`

How devices find a `hex serve` server on the local network without typing its address. Researched December 2026 against mdns-sd 0.23.1.

## Decision

- **Mechanism:** mDNS/DNS-SD ([RFC 6762], [RFC 6763]). It is the standard, every OS already runs a responder for it, and Apple's own guidance steers custom UDP discovery towards Bonjour ([TN3179] "Identify the Wi-Fi interface correctly").
- **Crate:** [`mdns-sd`] 0.23.1 with `default-features = false`. It runs its own daemon thread, talks over `flume` channels, and needs no async runtime. Its dependencies (`mio`, `socket2`, `flume`, `fastrand`, `if-addrs`, `socket-pktinfo`) are small ([Cargo.toml][mdns-cargo]). Keep one `ServiceDaemon` per process where you can ([#478]).
- **Service type:** `_hex._tcp.local.`. `hex` is a valid service name under [RFC 6335] (at most 15 characters: letters, digits and hyphens; [RFC 6763 §7]). As of this writing it is not in the [IANA service-name registry][iana], and neither is port 7323. Registering it is optional.
- **Instance name:** the server's display name, cut to 63 bytes (one DNS label, [RFC 6763 §4.1]).
- **TXT keys:** `protocol=<version>` and `name=<server name>`. Both keys are 9 characters or fewer, which RFC 6763 §6.4 recommends, and DNS-SD keys compare case-insensitively ([RFC 6763 §6.4]). Leave out `txtvers`. RFC 6763 §6.7 makes it optional and says it versions the TXT format, not the protocol ([RFC 6763 §6.7]). Advertise nothing else (see Security).
- **macOS `Info.plist`:**
  - Add `NSLocalNetworkUsageDescription`. It is required: any app that touches the local network shows this text in the system alert ([TN3179], [NSLocalNetworkUsageDescription]).
  - Add `NSBonjourServices` = `["_hex._tcp"]`. Apple requires it only for the Bonjour APIs ([TN3179] "Essentials"; [NSBonjourServices]), and `mdns-sd` uses raw multicast sockets. It costs nothing and keeps the app correct if it ever moves to `dns_sd`/`NWBrowser`.
  - No entitlement is needed. "The multicast entitlement isn't required on macOS" ([TN3179]).
- **Windows browsing:** Hex ships `mdns-sd` for browsing on Windows too, so one code path covers every OS. A firewall that drops the answers leaves the list empty while the typed address keeps working (see Windows). Browsing through `DnsServiceBrowse` is the follow-up if that proves common.
- **One search per screen:** the device starts a fresh search each time the address step or the Pair sheet opens and stops it when they close, which also picks up a Local Network permission granted while the previous search waited.
- **Typed address stays first-class.** Discovery only fills in a suggestion. Any discovery error, whether the socket fails to open, the user denies the prompt, the firewall drops traffic, or a VPN carries no multicast, should show an empty or explanatory list and never block or delay a typed address.

## Options considered

| Option | Pros | Cons |
| --- | --- | --- |
| **`mdns-sd` (pure Rust)** | One code path on every OS; no system SDK; no async runtime; actively maintained (0.23.1, Dec 2026); compatibility tested against Avahi, `dns-sd`, and iOS Bonjour ([README][mdns-readme]); probing, conflict resolution, goodbye packets, and known-answer suppression all implemented ([README][mdns-readme]) | Runs a second mDNS stack beside the OS's own, which Avahi warns is "not recommended" ([avahi socket.c]); binds UDP 5353 itself, so the Windows firewall sees Hex receiving inbound UDP (see Windows); merges a service found on several interfaces into one result ([#437]); described as beta ([README][mdns-readme]) |
| **Native APIs** (Bonjour `dns_sd` on macOS, `DnsServiceBrowse`/`DnsServiceRegister` on Windows 10+, Avahi on Linux) | Uses the OS responder, so no second stack and no extra socket on 5353. On Windows the system DNS Client service does the traffic ([DnsServiceBrowse], [MS mDNS blog]) | Three implementations to maintain. Avahi needs `avahi-daemon` running plus D-Bus or `libavahi-client` at runtime. The Windows API covers less than Bonjour (no TXT-change following) |
| **[`zeroconf`]** 0.18 | One API that wraps Bonjour and Avahi | Needs the Bonjour SDK installed on Windows and `libavahi-client` on Linux ([zeroconf README]); only about 86k recent downloads |
| **[`astro-dnssd`]** 0.3 | Thin `dns_sd` wrapper | Needs the Bonjour SDK on Windows (optional native path behind a feature flag) and `avahi-compat-libdns_sd` on Linux ([astro README]); registration and browsing only, with name resolution still to do |
| **[`libmdns`]** 0.10 | Pure Rust | Responder only (it cannot browse) and depends on `tokio` |
| **[`searchlight`]** 0.3 | Pure Rust, built for UIs | Last released Sept 2023; depends on `tokio` and the deprecated `trust-dns-client` |
| **Custom UDP broadcast** | Trivial wire format | Same prompts on macOS and Windows as mDNS ([TN3179] lists sending and receiving broadcast as local network operations). No other tool sees it, and Apple tells developers to use Bonjour instead ([TN3179]) |

`mdns-sd` wins on one code path and no system dependencies. The one place it does worse than a native API is browsing on Windows (see below).

## Platform notes

### Sharing UDP 5353 with the OS responder

`mdns-sd` opens its sockets with `SO_REUSEADDR`, and on Unix also tries `SO_REUSEPORT`, logging and continuing if that is unsupported. It then binds `0.0.0.0:5353` / `[::]:5353` and joins the group on each interface ([`new_socket` in service_daemon.rs][mdns-src]). It sends queries from port 5353, so responders answer by multicast ([RFC 6762 §6]), and every socket in the group receives them. Multicast loopback is on by default ([service_daemon.rs][mdns-src]), so a server and a browser on the same machine see each other.

- **Linux/Avahi:** `avahi-daemon` sets `SO_REUSEADDR` and `SO_REUSEPORT` on its 5353 socket so that other stacks can share it ([avahi socket.c]). The exception is `disallow-other-stacks=yes` in `avahi-daemon.conf`, which locks the port, and then `mdns-sd` fails to bind ([avahi-daemon.conf(5)]). Hex works without Avahi at all.
- **macOS:** `mdns-sd`'s own CI runs on `macos-15` runners beside `mDNSResponder`. Its only problem there was Local Network privacy, not the port ([#531]).
- **Windows:** the DNS Client (`Dnscache`) service has answered mDNS since Windows 10 1703. Several processes (Chrome, Edge, Teams) share 5353 with it ([MS mDNS blog]).

### macOS 15+ (Local Network privacy)

- These all need Local Network access and trigger the one-time alert: sending a UDP multicast, **receiving** an incoming UDP multicast, outgoing TCP to a LAN address, and any Bonjour browse, register, or resolve. Listening for and accepting incoming TCP does not ([TN3179] "Local network operations").
- Hex already makes an outgoing TCP connection to a typed LAN address, so a paired LAN server needs the permission anyway. Discovery only makes the prompt show up earlier.
- When the alert appears, the system may refuse the operation straight away, before the user answers ([TN3179]). `mdns-sd` sends then fail with `EHOSTUNREACH` ([#531]). A browse re-queries with doubling delays of 1 s, 2 s, 4 s, and so on, up to 1 h ([service_daemon.rs][mdns-src]). After the user allows access, the list may stay empty until the next query. Start a fresh browse each time the pairing sheet opens, or restart it after a short delay.
- Local Network privacy identifies the app by its code signature and main-executable UUID. Use a Developer ID-signed build to test the real prompt ([TN3179] "Build-time considerations").
- Command-line tools run from Terminal or SSH, `launchd` daemons, and root are exempt ([TN3179] "macOS considerations"). `cargo run` from a terminal and a `hex serve` started over SSH or by `launchd` therefore never prompt. A `launchd` *agent* does prompt.
- macOS 15.0 has known Local Network privacy bugs. Test on 15.1 or later ([TN3179] "Historical considerations").

### Windows

- **Server (`hex serve`):** it accepts TCP on 7323 anyway, so the user already meets the firewall prompt or needs a rule. Binding 5353 for the advertisement falls under the same per-app rule.
- **Desktop browsing with `mdns-sd`:** answers arrive as inbound UDP on Hex's own 5353 socket. Inbound traffic is blocked by default. The first time an app with no allow rule communicates, Windows asks an administrator to allow or block it. If a non-administrator dismisses or answers the prompt, Windows creates **block** rules whatever they choose, and app rules match the full executable path ([MS firewall rules]).
- Hex's Windows installer runs without administrator rights and installs per user under `versions\<version>\hex.exe` (`docs/windows.md`). It therefore cannot add a rule ahead of time, and a path-based rule may not carry over to the next version.
- The built-in "mDNS (UDP-In)" rule appears to belong to the `svchost`/`Dnscache` listener, not to all programs ([MS mDNS blog] and its comments). Check this on a real machine with `Get-NetFirewallRule -DisplayName "mDNS (UDP-In)" | Get-NetFirewallApplicationFilter`.
- **Consequence:** expect a firewall prompt the first time someone opens discovery on Windows, and silent failure for standard users. If that is unacceptable, browse on Windows with `DnsServiceBrowse` (Windows 10+, `dnsapi.dll`, [DnsServiceBrowse]). The DNS Client service then does the network traffic. The `windows-sys` crate Hex already depends on exposes it through the `Win32_NetworkManagement_Dns` feature, so no new crate is needed. Keep `mdns-sd` for the server advertisement.

### Linux (X11 and Wayland alike)

- No daemon is required, because `mdns-sd` speaks mDNS itself. Avahi can run alongside it (see above).
- **firewalld:** the default `public` zone allows only `ssh` and `dhcpv6-client`. The `home` zone adds `mdns` ([firewalld public.xml], [firewalld home.xml]). On `public`, browsing finds nothing until `firewall-cmd --add-service=mdns` is run. A server additionally needs 7323/tcp opened.
- **ufw:** `before.rules` accepts IPv4 mDNS (`-d 224.0.0.251 --dport 5353`) even under the default incoming policy of deny ([ufw before.rules]).

## Security

- Discovery is unauthenticated. Anyone on the link can advertise `_hex._tcp`, and RFC 6762 says it assumes "cooperating participants" ([RFC 6762 §21]). Treat a discovered entry as a suggested address only. Trust still comes from the 6-digit SPAKE2 code and the pinned certificate, which is what lets a spoofed advertisement fail safely.
- TXT, the instance name, and the host name go out in cleartext to everyone on the LAN. Advertise only what the pairing sheet needs: the display name and protocol version. Never advertise a certificate fingerprint as a trust anchor, a pairing code or any part of one, account or user names, OS or model details, or whether the server is paired. A fingerprint could be advertised as a hint, but it must not skip code entry.
- Cap `name` at a short length and sanitise it before display (it is attacker-controlled text). The 1,452-byte default packet limit bounds the whole record ([README][mdns-readme]).

## Sources

[RFC 6762]: https://www.rfc-editor.org/rfc/rfc6762
[RFC 6762 §6]: https://www.rfc-editor.org/rfc/rfc6762#section-6
[RFC 6762 §21]: https://www.rfc-editor.org/rfc/rfc6762#section-21
[RFC 6763]: https://www.rfc-editor.org/rfc/rfc6763
[RFC 6763 §4.1]: https://www.rfc-editor.org/rfc/rfc6763#section-4.1
[RFC 6763 §6.4]: https://www.rfc-editor.org/rfc/rfc6763#section-6.4
[RFC 6763 §6.7]: https://www.rfc-editor.org/rfc/rfc6763#section-6.7
[RFC 6763 §7]: https://www.rfc-editor.org/rfc/rfc6763#section-7
[RFC 6335]: https://www.rfc-editor.org/rfc/rfc6335
[iana]: https://www.iana.org/assignments/service-names-port-numbers/service-names-port-numbers.xhtml
[TN3179]: https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy
[NSLocalNetworkUsageDescription]: https://developer.apple.com/documentation/bundleresources/information-property-list/nslocalnetworkusagedescription
[NSBonjourServices]: https://developer.apple.com/documentation/bundleresources/information-property-list/nsbonjourservices
[DnsServiceBrowse]: https://learn.microsoft.com/en-us/windows/win32/api/windns/nf-windns-dnsservicebrowse
[MS mDNS blog]: https://techcommunity.microsoft.com/blog/networkingblog/mdns-in-the-enterprise/3275777
[MS firewall rules]: https://learn.microsoft.com/en-us/windows/security/operating-system-security/network-security/windows-firewall/rules
[`mdns-sd`]: https://docs.rs/mdns-sd/0.23.1/mdns_sd/
[mdns-readme]: https://github.com/keepsimple1/mdns-sd/blob/main/README.md
[mdns-cargo]: https://github.com/keepsimple1/mdns-sd/blob/main/Cargo.toml
[mdns-src]: https://github.com/keepsimple1/mdns-sd/blob/main/src/service_daemon.rs
[#437]: https://github.com/keepsimple1/mdns-sd/issues/437
[#478]: https://github.com/keepsimple1/mdns-sd/issues/478
[#531]: https://github.com/keepsimple1/mdns-sd/pull/531
[`zeroconf`]: https://crates.io/crates/zeroconf
[zeroconf README]: https://github.com/windy1/zeroconf-rs/blob/master/README.md
[`astro-dnssd`]: https://crates.io/crates/astro-dnssd
[astro README]: https://github.com/AstroHQ/astro-dnssd/blob/master/README.md
[`libmdns`]: https://crates.io/crates/libmdns
[`searchlight`]: https://crates.io/crates/searchlight
[avahi socket.c]: https://github.com/avahi/avahi/blob/master/avahi-core/socket.c
[avahi-daemon.conf(5)]: https://github.com/avahi/avahi/blob/master/man/avahi-daemon.conf.5.xml.in
[firewalld public.xml]: https://github.com/firewalld/firewalld/blob/main/config/zones/public.xml
[firewalld home.xml]: https://github.com/firewalld/firewalld/blob/main/config/zones/home.xml
[ufw before.rules]: https://git.launchpad.net/ufw/tree/conf/before.rules

- RFC 6762, Multicast DNS: <https://www.rfc-editor.org/rfc/rfc6762>
- RFC 6763, DNS-Based Service Discovery: <https://www.rfc-editor.org/rfc/rfc6763>
- RFC 6335, service name rules: <https://www.rfc-editor.org/rfc/rfc6335>
- IANA service names and port numbers: <https://www.iana.org/assignments/service-names-port-numbers/service-names-port-numbers.xhtml>
- Apple TN3179, Understanding local network privacy: <https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy>
- Apple, NSLocalNetworkUsageDescription and NSBonjourServices: <https://developer.apple.com/documentation/bundleresources/information-property-list/nslocalnetworkusagedescription>, <https://developer.apple.com/documentation/bundleresources/information-property-list/nsbonjourservices>
- Microsoft Learn, DnsServiceBrowse and DnsServiceRegister: <https://learn.microsoft.com/en-us/windows/win32/api/windns/nf-windns-dnsservicebrowse>, <https://learn.microsoft.com/en-us/windows/win32/api/windns/nf-windns-dnsserviceregister>
- Microsoft Learn, Windows Firewall rules: <https://learn.microsoft.com/en-us/windows/security/operating-system-security/network-security/windows-firewall/rules>
- Microsoft Networking Blog, mDNS in the Enterprise: <https://techcommunity.microsoft.com/blog/networkingblog/mdns-in-the-enterprise/3275777>
- mdns-sd source, README, and issues #437, #478, #531: <https://github.com/keepsimple1/mdns-sd>
- zeroconf-rs and astro-dnssd READMEs: <https://github.com/windy1/zeroconf-rs>, <https://github.com/AstroHQ/astro-dnssd>
- Avahi `socket.c` and `avahi-daemon.conf(5)`: <https://github.com/avahi/avahi>
- firewalld zone files: <https://github.com/firewalld/firewalld/tree/main/config/zones>
- ufw `before.rules`: <https://git.launchpad.net/ufw/tree/conf/before.rules>

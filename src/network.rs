use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Debug, Clone, Default)]
pub struct NetworkInfo {
    pub radmin_or_vpn_ip: Option<String>,
    pub lan_ip: Option<String>,
    pub public_ip: Option<String>,
    pub all_local_ips: Vec<(String, String)>, // (label, ip)
    pub fetching_public: bool,
    pub local_ready: bool,
}

impl NetworkInfo {
    /// Best IP to give to friends (prefers Radmin/Hamachi VPN, then public IP, then LAN, then localhost).
    pub fn best_friend_ip(&self) -> String {
        if let Some(vpn) = &self.radmin_or_vpn_ip {
            return vpn.clone();
        }
        if let Some(pub_ip) = &self.public_ip {
            return pub_ip.clone();
        }
        if let Some(lan) = &self.lan_ip {
            return lan.clone();
        }
        "127.0.0.1".to_string()
    }
}

pub type SharedNetworkInfo = Arc<Mutex<NetworkInfo>>;

/// Start non-blocking local interface discovery (Win32 GetAdaptersAddresses, <1 ms)
/// and public IP lookup on a background thread so window startup never stalls.
pub fn detect_network_async(ctx: Option<eframe::egui::Context>) -> SharedNetworkInfo {
    let info = Arc::new(Mutex::new(NetworkInfo {
        fetching_public: true,
        local_ready: false,
        ..Default::default()
    }));
    let info_local = Arc::clone(&info);
    let ctx_local = ctx.clone();
    thread::spawn(move || {
        let local = detect_local_interfaces();
        if let Ok(mut g) = info_local.lock() {
            g.radmin_or_vpn_ip = local.radmin_or_vpn_ip;
            g.lan_ip = local.lan_ip;
            g.all_local_ips = local.all_local_ips;
            g.local_ready = true;
        }
        if let Some(c) = ctx_local {
            c.request_repaint();
        }
    });
    refresh_public_ip_async(Arc::clone(&info), ctx);
    info
}

pub fn refresh_all_network(shared: &SharedNetworkInfo) {
    let local = detect_local_interfaces();
    if let Ok(mut g) = shared.lock() {
        g.radmin_or_vpn_ip = local.radmin_or_vpn_ip;
        g.lan_ip = local.lan_ip;
        g.all_local_ips = local.all_local_ips;
        g.local_ready = true;
    }
    refresh_public_ip_async(Arc::clone(shared), None);
}

fn refresh_public_ip_async(shared: SharedNetworkInfo, ctx: Option<eframe::egui::Context>) {
    if let Ok(mut g) = shared.lock() {
        g.fetching_public = true;
    }
    thread::spawn(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .user_agent("AC-Server-Launcher/0.3")
            .timeout_global(Some(std::time::Duration::from_secs(5)))
            .build()
            .into();

        let pub_ip = agent
            .get("https://api.ipify.org")
            .call()
            .ok()
            .and_then(|resp| resp.into_body().read_to_string().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.len() <= 45);

        if let Ok(mut g) = shared.lock() {
            g.public_ip = pub_ip;
            g.fetching_public = false;
        }
        if let Some(c) = ctx {
            c.request_repaint();
        }
    });
}

#[cfg(windows)]
fn detect_local_interfaces() -> NetworkInfo {
    const AF_INET: u32 = 2;
    const GAA_FLAG_SKIP_ANYCAST: u32 = 0x0002;
    const GAA_FLAG_SKIP_MULTICAST: u32 = 0x0004;
    const GAA_FLAG_SKIP_DNS_SERVER: u32 = 0x0008;
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    const ERROR_SUCCESS: u32 = 0;
    const IF_OPER_STATUS_UP: u32 = 1;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct SockAddrIn {
        sin_family: u16,
        sin_port: u16,
        sin_addr: [u8; 4],
        sin_zero: [u8; 8],
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct SocketAddress {
        lpSockaddr: *const SockAddrIn,
        iSockaddrLength: i32,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IpAdapterUnicastAddress {
        Length: u32,
        Flags: u32,
        Next: *mut IpAdapterUnicastAddress,
        Address: SocketAddress,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IpAdapterAddresses {
        Length: u32,
        IfIndex: u32,
        Next: *mut IpAdapterAddresses,
        AdapterName: *const u8,
        FirstUnicastAddress: *mut IpAdapterUnicastAddress,
        FirstAnycastAddress: *const core::ffi::c_void,
        FirstMulticastAddress: *const core::ffi::c_void,
        FirstDnsServerAddress: *const core::ffi::c_void,
        DnsSuffix: *const u16,
        Description: *const u16,
        FriendlyName: *const u16,
        PhysicalAddress: [u8; 8],
        PhysicalAddressLength: u32,
        Flags: u32,
        Mtu: u32,
        IfType: u32,
        OperStatus: u32,
    }

    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetAdaptersAddresses(
            Family: u32,
            Flags: u32,
            Reserved: *mut core::ffi::c_void,
            AdapterAddresses: *mut IpAdapterAddresses,
            SizePointer: *mut u32,
        ) -> u32;
    }

    unsafe fn read_wide_cstr(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while unsafe { *ptr.add(len) } != 0 && len < 256 {
            len += 1;
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
        String::from_utf16_lossy(slice)
    }

    let mut info = NetworkInfo::default();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut buf_len: u32 = 16 * 1024;
    let mut buf: Vec<u8> = vec![0u8; buf_len as usize];

    let mut ret = unsafe {
        GetAdaptersAddresses(
            AF_INET,
            flags,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut IpAdapterAddresses,
            &mut buf_len,
        )
    };
    if ret == ERROR_BUFFER_OVERFLOW {
        buf.resize(buf_len as usize, 0u8);
        ret = unsafe {
            GetAdaptersAddresses(
                AF_INET,
                flags,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut IpAdapterAddresses,
                &mut buf_len,
            )
        };
    }

    if ret != ERROR_SUCCESS {
        return info;
    }

    let mut adapter = buf.as_ptr() as *const IpAdapterAddresses;
    while !adapter.is_null() {
        let a = unsafe { &*adapter };
        if a.OperStatus == IF_OPER_STATUS_UP {
            let alias = unsafe { read_wide_cstr(a.FriendlyName) };
            let mut unicast = a.FirstUnicastAddress as *const IpAdapterUnicastAddress;
            while !unicast.is_null() {
                let u = unsafe { &*unicast };
                if !u.Address.lpSockaddr.is_null()
                    && u.Address.iSockaddrLength >= std::mem::size_of::<SockAddrIn>() as i32
                {
                    let sa = unsafe { &*u.Address.lpSockaddr };
                    if sa.sin_family as u32 == AF_INET {
                        let [b0, b1, b2, b3] = sa.sin_addr;
                        let ip = format!("{}.{}.{}.{}", b0, b1, b2, b3);
                        if ip != "127.0.0.1" && !(b0 == 169 && b1 == 254) {
                            let lower = alias.to_lowercase();
                            if lower.contains("radmin")
                                || lower.contains("hamachi")
                                || lower.contains("zerotier")
                                || lower.contains("tailscale")
                                || b0 == 26
                                || b0 == 25
                            {
                                let label = format!("VPN ({})", alias);
                                if info.radmin_or_vpn_ip.is_none() {
                                    info.radmin_or_vpn_ip = Some(ip.clone());
                                }
                                info.all_local_ips.push((label, ip));
                            } else {
                                if info.lan_ip.is_none()
                                    && (b0 == 192 && b1 == 168
                                        || b0 == 10
                                        || (b0 == 172 && (16..=31).contains(&b1)))
                                {
                                    info.lan_ip = Some(ip.clone());
                                }
                                info.all_local_ips.push((alias.clone(), ip));
                            }
                        }
                    }
                }
                unicast = u.Next;
            }
        }
        adapter = a.Next;
    }

    info
}

#[cfg(not(windows))]
fn detect_local_interfaces() -> NetworkInfo {
    NetworkInfo::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_adapter_enum_is_fast() {
        let start = std::time::Instant::now();
        let net = detect_local_interfaces();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        println!(
            "NET_LOCAL: {:.2} ms | vpn={:?} | lan={:?} | count={}",
            elapsed_ms,
            net.radmin_or_vpn_ip,
            net.lan_ip,
            net.all_local_ips.len()
        );
        assert!(elapsed_ms < 50.0, "expected <50 ms, got {:.2} ms", elapsed_ms);
    }
}

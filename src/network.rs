use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Default)]
pub struct NetworkInfo {
    pub radmin_or_vpn_ip: Option<String>,
    pub lan_ip: Option<String>,
    pub public_ip: Option<String>,
    pub all_local_ips: Vec<(String, String)>, // (label, ip)
    pub fetching_public: bool,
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

pub fn detect_network_async() -> SharedNetworkInfo {
    let info = Arc::new(Mutex::new(detect_local_interfaces()));
    refresh_public_ip_async(Arc::clone(&info));
    info
}

pub fn refresh_all_network(shared: &SharedNetworkInfo) {
    let local = detect_local_interfaces();
    if let Ok(mut g) = shared.lock() {
        g.radmin_or_vpn_ip = local.radmin_or_vpn_ip;
        g.lan_ip = local.lan_ip;
        g.all_local_ips = local.all_local_ips;
    }
    refresh_public_ip_async(Arc::clone(shared));
}

fn refresh_public_ip_async(shared: SharedNetworkInfo) {
    if let Ok(mut g) = shared.lock() {
        g.fetching_public = true;
    }
    thread::spawn(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .user_agent("AC-Server-Launcher/0.2")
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
    });
}

fn detect_local_interfaces() -> NetworkInfo {
    let mut info = NetworkInfo::default();

    // Query Windows IPv4 addresses with adapter names via PowerShell (clean & locale-independent)
    let mut cmd = Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        "Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.IPAddress -ne '127.0.0.1' -and $_.IPAddress -notlike '169.254.*' } | ForEach-Object { \"$($_.InterfaceAlias)|$($_.IPAddress)\" }",
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let Some((alias_raw, ip_raw)) = line.split_once('|') else {
                    continue;
                };
                let alias = alias_raw.trim();
                let ip = ip_raw.trim();
                if ip.is_empty() {
                    continue;
                }
                let lower = alias.to_lowercase();

                if lower.contains("radmin")
                    || lower.contains("hamachi")
                    || lower.contains("zerotier")
                    || lower.contains("tailscale")
                    || ip.starts_with("26.")
                    || ip.starts_with("25.")
                {
                    let label = format!("VPN ({})", alias);
                    if info.radmin_or_vpn_ip.is_none() {
                        info.radmin_or_vpn_ip = Some(ip.to_string());
                    }
                    info.all_local_ips.push((label, ip.to_string()));
                } else {
                    if info.lan_ip.is_none()
                        && (ip.starts_with("192.168.")
                            || ip.starts_with("10.")
                            || ip.starts_with("172."))
                    {
                        info.lan_ip = Some(ip.to_string());
                    }
                    info.all_local_ips.push((alias.to_string(), ip.to_string()));
                }
            }
        }
    }

    info
}

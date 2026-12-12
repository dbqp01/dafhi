//! Persistent WAN gateway: asks the home router (UPnP, NAT-PMP or PCP) to keep
//! the sync port forwarded while the server runs, so an already-paired phone can
//! sync outside the LAN. The portmapper service renews the mapping at half its
//! lease automatically; this module only mirrors its state for the UI and the
//! pairing URL.
//!
//! Limitations (by design, no external infrastructure): carrier-grade NAT and
//! routers with UPnP/NAT-PMP/PCP disabled cannot be traversed. Windows Firewall
//! may still block inbound connections until the user allows Ciacco.
//!
//! shortcut: the forwarded server speaks plain HTTP, so the bearer token and
//! track bytes are readable by anyone on the path. Add TLS before recommending
//! WAN sync over untrusted Wi-Fi.

use std::net::SocketAddrV4;
use std::num::NonZeroU16;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use portmapper::{Client, Config, Protocol};
use tokio::task::JoinHandle;

use crate::models::SyncGatewayInfo;
use crate::sync::SYNC_PROTOCOL_VERSION;

const FIRST_MAPPING_TIMEOUT: Duration = Duration::from_secs(8);
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);

pub struct RunningGateway {
    client: Client,
    info: Arc<Mutex<SyncGatewayInfo>>,
    wan_url: Arc<Mutex<Option<String>>>,
    task: JoinHandle<()>,
}

impl RunningGateway {
    pub fn info(&self) -> SyncGatewayInfo {
        self.info
            .lock()
            .map(|info| info.clone())
            .unwrap_or_default()
    }

    pub fn wan_url(&self) -> Option<String> {
        self.wan_url.lock().ok().and_then(|url| url.clone())
    }

    pub async fn stop(self) {
        self.client.deactivate();
        // Give the service a moment to send the removal before the client (and its
        // task) is dropped. A stale mapping would point at a closed port anyway.
        tokio::time::sleep(Duration::from_millis(250)).await;
        self.task.abort();
    }
}

/// Starts the mapping service. Returns `None` for an invalid port; a router that
/// refuses the mapping is reported through `SyncGatewayInfo.error`.
pub fn start_gateway(
    local_port: u16,
    token: String,
    wan_url: Arc<Mutex<Option<String>>>,
) -> Option<RunningGateway> {
    let port = NonZeroU16::new(local_port)?;
    let client = Client::new(Config {
        enable_upnp: true,
        enable_pcp: true,
        enable_nat_pmp: true,
        protocol: Protocol::Tcp,
    });
    let mut external_rx = client.watch_external_address();
    client.update_local_port(port);

    let info = Arc::new(Mutex::new(SyncGatewayInfo {
        local_port,
        ..Default::default()
    }));
    let task_info = Arc::clone(&info);
    let task_url = Arc::clone(&wan_url);
    let probe_client = client.clone();

    let task = tokio::spawn(async move {
        let first_mapping = tokio::time::sleep(FIRST_MAPPING_TIMEOUT);
        tokio::pin!(first_mapping);
        let mut mapping_seen = false;
        let mut probed = false;
        // A router that was busy/asleep when the server started never retries on
        // its own; ask the service again until a mapping exists.
        let mut retry = tokio::time::interval(Duration::from_secs(60));
        retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        retry.tick().await;

        loop {
            tokio::select! {
                changed = external_rx.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let address = *external_rx.borrow_and_update();
                    mapping_seen = address.is_some();
                    apply_mapping(&task_info, &task_url, &token, address);
                }
                _ = &mut first_mapping, if !mapping_seen && !probed => {
                    // No mapping after the timeout: tell the user why, but keep the
                    // service alive so a late router answer still opens the port.
                    probed = true;
                    let reason = match tokio::time::timeout(PROBE_TIMEOUT, probe_client.probe()).await {
                        Ok(Ok(Ok(probe))) if !probe.upnp && !probe.nat_pmp && !probe.pcp => {
                            "El router no ofrece UPnP, NAT-PMP ni PCP; abre el puerto manualmente."
                        }
                        Ok(Ok(Ok(_))) => "El router acepta UPnP pero aún no abrió el puerto.",
                        _ => "No se pudo hablar con el router para abrir el puerto.",
                    };
                    if let Ok(mut current) = task_info.lock() {
                        if current.url.is_none() {
                            current.error = Some(reason.to_string());
                        }
                    }
                }
                _ = retry.tick() => {
                    if !mapping_seen {
                        probe_client.procure_mapping();
                    }
                }
            }
        }
    });

    Some(RunningGateway {
        client,
        info,
        wan_url,
        task,
    })
}

fn apply_mapping(
    info: &Arc<Mutex<SyncGatewayInfo>>,
    wan_url: &Arc<Mutex<Option<String>>>,
    token: &str,
    address: Option<SocketAddrV4>,
) {
    // A "public" address behind CGNAT (100.64/10, RFC1918) is not reachable from
    // the internet, so surfacing it as a WAN URL would only mislead.
    let public = address.filter(|addr| is_public_ipv4(*addr.ip()));
    let url = public.map(|addr| {
        format!(
            "ciacco-sync://{}:{}?v={SYNC_PROTOCOL_VERSION}&token={token}",
            addr.ip(),
            addr.port()
        )
    });
    if let Ok(mut current) = wan_url.lock() {
        *current = url.clone();
    }
    if let Ok(mut current) = info.lock() {
        current.available = url.is_some();
        current.url = url;
        current.external_ip = public.map(|addr| addr.ip().to_string());
        current.external_port = public.map(|addr| addr.port()).unwrap_or(0);
        current.error = if address.is_some() && public.is_none() {
            Some(
                "Tu conexión no tiene una IP pública (CGNAT); fuera de casa no se podrá conectar."
                    .to_string(),
            )
        } else {
            None
        };
    }
}

fn is_public_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    let cgnat = octets[0] == 100 && (64..128).contains(&octets[1]);
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || cgnat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn cgnat_and_private_addresses_are_not_public() {
        assert!(!is_public_ipv4(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(!is_public_ipv4(Ipv4Addr::new(100, 127, 255, 254)));
        assert!(!is_public_ipv4(Ipv4Addr::new(192, 168, 1, 10)));
        assert!(!is_public_ipv4(Ipv4Addr::new(10, 0, 0, 1)));
        assert!(!is_public_ipv4(Ipv4Addr::new(127, 0, 0, 1)));
        assert!(is_public_ipv4(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(is_public_ipv4(Ipv4Addr::new(1, 1, 1, 1)));
        assert!(is_public_ipv4(Ipv4Addr::new(8, 8, 8, 8)));
    }
}

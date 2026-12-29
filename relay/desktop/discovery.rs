use crate::driver;
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

const PC: &str = "_qusb-pc._tcp.local.";
const HMD: &str = "_qusb-hmd._tcp.local.";
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Peer {
    pub ip: Ipv4Addr,
    pub method: u8,
    pub state: &'static str,
}

fn peer(
    ip: Ipv4Addr,
    port: u16,
    version: &str,
    modes: &str,
    mode: &str,
    state: &str,
) -> Option<Peer> {
    let method = match mode {
        "0" => 0,
        "1" => 1,
        "2" => 2,
        _ => return None,
    };
    let state = match state {
        "idle" => "待機",
        "ready" => "共有中",
        "busy" => "使用中",
        _ => return None,
    };
    if !ip.is_private()
        || version != "1"
        || modes != "012"
        || port != if method == 0 { 3240 } else { 3241 }
    {
        return None;
    }
    Some(Peer { ip, method, state })
}

#[derive(Default)]
pub struct Directory {
    pub local: Vec<Ipv4Addr>,
    devices: BTreeMap<String, Vec<Peer>>,
}
impl Directory {
    pub fn peers(&self) -> Vec<Peer> {
        let mut result: Vec<_> = self.devices.values().flatten().cloned().collect();
        result.sort();
        result.dedup();
        result
    }
    fn update(&mut self, name: String, entries: Vec<Peer>) {
        self.devices.remove(&name);
        if !entries.is_empty() && self.devices.len() < 32 {
            self.devices.insert(name, entries);
        }
    }
}

pub type Shared = Arc<Mutex<Directory>>;

fn discover(
    ips: &[Ipv4Addr],
    busy: bool,
    directory: &Shared,
    stop: &AtomicBool,
    active: &AtomicBool,
) -> mdns_sd::Result<()> {
    let daemon = ServiceDaemon::new()?;
    let token = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let mut registrations = Vec::new();
    let result = (|| {
        daemon.disable_interface(IfKind::All)?;
        for ip in ips {
            daemon.enable_interface(IfKind::Addr((*ip).into()))?;
        }
        let events = daemon.browse(HMD)?;
        for (i, ip) in ips.iter().enumerate() {
            let name = format!("qusb-{token}-{i}");
            let props = [
                ("v", "1"),
                ("modes", "012"),
                ("state", if busy { "busy" } else { "idle" }),
            ];
            let mut service = ServiceInfo::new(
                PC,
                &name,
                &format!("{name}.local."),
                std::net::IpAddr::V4(*ip),
                3240,
                &props[..],
            )?;
            service.set_interfaces(vec![IfKind::Addr((*ip).into())]);
            registrations.push(service.get_fullname().to_owned());
            daemon.register(service)?;
        }
        let mut checked = Instant::now();
        while !stop.load(Ordering::Acquire) && busy == active.load(Ordering::Acquire) {
            if checked.elapsed() >= Duration::from_secs(30) {
                if driver::private_ips() != ips {
                    break;
                }
                checked = Instant::now();
            }
            match events.recv_timeout(Duration::from_millis(250)) {
                Ok(ServiceEvent::ServiceResolved(s)) => {
                    let txt = |key: &str| s.get_property_val_str(key).unwrap_or("");
                    let peers = s
                        .get_addresses_v4()
                        .into_iter()
                        .filter_map(|ip| {
                            peer(
                                ip,
                                s.get_port(),
                                txt("v"),
                                txt("modes"),
                                txt("mode"),
                                txt("state"),
                            )
                        })
                        .take(8)
                        .collect();
                    directory
                        .lock()
                        .unwrap()
                        .update(s.get_fullname().to_lowercase(), peers);
                }
                Ok(ServiceEvent::ServiceRemoved(_, name)) => directory
                    .lock()
                    .unwrap()
                    .update(name.to_lowercase(), vec![]),
                _ => {}
            }
        }
        Ok(())
    })();
    let _ = daemon.stop_browse(HMD);
    for name in registrations {
        if let Ok(rx) = daemon.unregister(&name) {
            let _ = rx.recv_timeout(Duration::from_millis(300));
        }
    }
    if let Ok(rx) = daemon.shutdown() {
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
    result
}

pub fn run(directory: Shared, stop: Arc<AtomicBool>, active: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        let ips = driver::private_ips();
        if stop.load(Ordering::Acquire) {
            break;
        }
        *directory.lock().unwrap() = Directory {
            local: ips.clone(),
            ..Default::default()
        };
        if ips.is_empty()
            || discover(
                &ips,
                active.load(Ordering::Acquire),
                &directory,
                &stop,
                &active,
            )
            .is_err()
        {
            for _ in 0..40 {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn advertisements_are_only_candidates() {
        let ip = "192.168.2.3".parse().unwrap();
        let hmd = peer(ip, 3241, "1", "012", "1", "ready").unwrap();
        for invalid in [
            peer(ip, 3241, "2", "012", "1", "ready"),
            peer(ip, 3240, "1", "012", "1", "ready"),
            peer(Ipv4Addr::LOCALHOST, 3240, "1", "012", "0", "ready"),
            peer(ip, 3240, "1", "012", "0", "spoof"),
        ] {
            assert_eq!(invalid, None);
        }
        let mut d = Directory::default();
        d.update("a".into(), vec![hmd.clone()]);
        let second = Peer {
            ip: "10.0.0.1".parse().unwrap(),
            ..hmd.clone()
        };
        d.update("b".into(), vec![second.clone(), hmd]);
        assert_eq!(d.peers().len(), 2);
        d.update("a".into(), vec![]);
        d.update("b".into(), vec![second.clone()]);
        assert_eq!(d.peers(), vec![second]);
        d.update("b".into(), vec![]);
        assert!(d.peers().is_empty());
    }
}

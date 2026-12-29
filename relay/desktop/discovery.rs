use crate::{
    driver::{self, Nic},
    identity::{self, Identity},
};
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

const PC: &str = "_qusb-pc._tcp.local.";
const HMD: &str = "_qusb-hmd._tcp.local.";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub ip: Ipv4Addr,
    pub method: u8,
    pub state: &'static str,
    pub saved: bool,
}
fn peer(ip: Ipv4Addr, id: &str, name: &str, mode: &str, state: &str) -> Option<Peer> {
    if !ip.is_private() || !identity::valid_id(id) || !identity::name_ok(name) {
        return None;
    }
    let method = match mode {
        "0" => 0,
        "1" => 1,
        "2" => 2,
        _ => return None,
    };
    let state = match state {
        "idle" => "待機",
        "busy" => "使用中",
        "ready" => "共有中",
        "pair" => "登録待ち",
        _ => return None,
    };
    Some(Peer {
        id: id.into(),
        name: name.into(),
        ip,
        method,
        state,
        saved: false,
    })
}

#[derive(Default)]
pub struct Directory {
    pub local: Vec<Nic>,
    pub status: String,
    pub refresh: bool,
    pub udp: bool,
    pub pins: Vec<(String, String)>,
    devices: BTreeMap<String, Vec<Peer>>,
}
impl Directory {
    pub fn peers(&self) -> Vec<Peer> {
        let mut list: BTreeMap<_, _> = self
            .devices
            .values()
            .flatten()
            .map(|p| ((p.id.clone(), p.ip), p.clone()))
            .collect();
        for (id, name) in &self.pins {
            let mut found = false;
            for p in list.values_mut().filter(|p| p.id == *id) {
                p.name = name.clone();
                p.saved = true;
                found = true;
            }
            if !found {
                list.insert(
                    (id.clone(), Ipv4Addr::UNSPECIFIED),
                    Peer {
                        id: id.clone(),
                        name: name.clone(),
                        ip: Ipv4Addr::UNSPECIFIED,
                        method: 0,
                        state: "検出待ち",
                        saved: true,
                    },
                );
            }
        }
        list.into_values().collect()
    }
    fn update(&mut self, key: String, entries: Vec<Peer>) {
        self.devices.remove(&key);
        if !entries.is_empty() && self.devices.len() < 64 {
            self.devices.insert(key, entries);
        }
    }
}
pub type Shared = Arc<Mutex<Directory>>;

fn advertise(
    nics: &[Nic],
    id: &str,
    name: &str,
    busy: bool,
) -> mdns_sd::Result<(ServiceDaemon, mdns_sd::Receiver<ServiceEvent>, Vec<String>)> {
    let daemon = ServiceDaemon::new()?;
    let mut names = vec![];
    let result = (|| {
        daemon.disable_interface(IfKind::All)?;
        for nic in nics {
            daemon.enable_interface(IfKind::Addr(nic.ip.into()))?;
        }
        let events = daemon.browse(HMD)?;
        for nic in nics {
            let instance = format!("qusb-{}-{}", &id[..12], nic.index);
            let props = [
                ("v", "2"),
                ("modes", "012"),
                ("id", id),
                ("name", name),
                ("state", if busy { "busy" } else { "idle" }),
            ];
            let mut info = ServiceInfo::new(
                PC,
                &instance,
                &format!("{instance}.local."),
                IpAddr::V4(nic.ip),
                3242,
                &props[..],
            )?;
            info.set_interfaces(vec![IfKind::Addr(nic.ip.into())]);
            names.push(info.get_fullname().to_owned());
            daemon.register(info)?;
        }
        Ok(events)
    })();
    match result {
        Ok(events) => Ok((daemon, events, names)),
        Err(e) => {
            let _ = daemon.shutdown();
            Err(e)
        }
    }
}

fn broadcast(n: &Nic) -> Option<Ipv4Addr> {
    if !(16..=30).contains(&n.prefix) {
        return None;
    }
    Some(Ipv4Addr::from(u32::from(n.ip) | (u32::MAX >> n.prefix)))
}

fn response(line: &str, token: &str, src: Ipv4Addr, nic: &Nic) -> Option<Peer> {
    if broadcast(nic).is_none() || (u32::from(src) ^ u32::from(nic.ip)) >> (32 - nic.prefix) != 0 {
        return None;
    }
    let f: Vec<_> = line.split('|').collect();
    if f.len() != 6 || f[0] != "QHM2" || f[3] != token {
        return None;
    }
    peer(src, f[1], f[2], f[5], f[4])
}

// Explicit 60s search only. One directed broadcast per eligible link every
// three seconds, no port scan, no broadcast forwarding or durable cache.
fn sockets(nics: &[Nic]) -> Vec<(UdpSocket, &Nic, Ipv4Addr)> {
    nics.iter()
        .filter_map(|n| {
            let dst = broadcast(n)?;
            let s = UdpSocket::bind((n.ip, 0)).ok()?;
            s.set_broadcast(true).ok()?;
            s.set_ttl(1).ok()?;
            s.set_nonblocking(true).ok()?;
            Some((s, n, dst))
        })
        .collect()
}

fn cycle(dir: &Shared, stop: &AtomicBool, active: &AtomicBool, id: &str) {
    let nics = match driver::interfaces() {
        Ok(n) => n,
        Err(msg) => {
            {
                let mut d = dir.lock().unwrap();
                d.local.clear();
                d.devices.clear();
                d.status = msg.into();
            }
            for _ in 0..40 {
                if stop.load(Ordering::Acquire) || dir.lock().unwrap().refresh {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            return;
        }
    };
    if stop.load(Ordering::Acquire) {
        return;
    }
    let name = identity::label(id);
    let busy = active.load(Ordering::Acquire);
    let ad = advertise(&nics, id, &name, busy).ok();
    let mut status = if ad.is_some() {
        "mDNS広告要求済"
    } else {
        "mDNS起動失敗 / UDP 5353を確認"
    };
    {
        let mut d = dir.lock().unwrap();
        d.local = nics.clone();
        d.devices.clear();
    }
    let mut since = Instant::now();
    let mut fallback = None;
    let mut token = String::new();
    let mut last = None;
    let mut udp = vec![];
    while !stop.load(Ordering::Acquire) && busy == active.load(Ordering::Acquire) {
        if since.elapsed() >= Duration::from_secs(30) {
            if driver::interfaces().ok().as_ref() != Some(&nics) {
                break;
            }
            since = Instant::now();
        }
        {
            let mut d = dir.lock().unwrap();
            if d.refresh {
                break;
            }
            if std::mem::take(&mut d.udp) {
                use ring::rand::SecureRandom;
                let mut random = [0; 8];
                if ring::rand::SystemRandom::new().fill(&mut random).is_ok() {
                    token = format!("{:016x}", u64::from_be_bytes(random));
                    udp = sockets(&nics);
                    fallback = Some(Instant::now());
                    last = None;
                }
            }
            if fallback.is_some_and(|t: Instant| t.elapsed() > Duration::from_secs(60)) {
                fallback = None;
                udp.clear();
                d.devices.retain(|key, _| !key.starts_with("udp:"));
            }
            d.status = format!(
                "{}{}",
                status,
                if fallback.is_none() {
                    ""
                } else if udp.is_empty() {
                    " / UDP不可（/16〜/30のみ）"
                } else {
                    " / UDP探索中"
                }
            );
        }
        let send = last.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(3));
        if send {
            last = Some(Instant::now());
        }
        for (s, n, dst) in &udp {
            if send
                && s.send_to(format!("QPC2|{id}|{name}|{token}").as_bytes(), (*dst, 3243))
                    .is_err()
            {
                status = "UDP送信失敗";
            }
            let mut buf = [0; 224];
            for _ in 0..16 {
                let Ok((k, SocketAddr::V4(src))) = s.recv_from(&mut buf) else {
                    break;
                };
                if src.port() != 3243 {
                    continue;
                }
                if let Some(p) = response(
                    std::str::from_utf8(&buf[..k]).unwrap_or(""),
                    &token,
                    *src.ip(),
                    n,
                ) {
                    dir.lock()
                        .unwrap()
                        .update(format!("udp:{}:{}", p.id, p.ip), vec![p]);
                }
            }
        }
        if let Some((_, rx, _)) = &ad {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(ServiceEvent::ServiceResolved(info)) => {
                    let txt = |key: &str| info.get_property_val_str(key).unwrap_or("");
                    let valid = txt("v") == "2" && txt("modes") == "012" && info.get_port() == 3242;
                    let list: Vec<_> = info
                        .get_addresses_v4()
                        .into_iter()
                        .filter(|_| valid)
                        .filter_map(|ip| {
                            peer(ip, txt("id"), txt("name"), txt("mode"), txt("state"))
                        })
                        .take(8)
                        .collect();
                    status = if list.is_empty() {
                        "旧版・不正広告を除外"
                    } else {
                        "mDNS応答あり"
                    };
                    dir.lock()
                        .unwrap()
                        .update(info.get_fullname().to_lowercase(), list);
                }
                Ok(ServiceEvent::ServiceRemoved(_, n)) => {
                    dir.lock().unwrap().update(n.to_lowercase(), vec![])
                }
                _ => {}
            }
        } else {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    if let Some((daemon, _, registrations)) = ad {
        let _ = daemon.stop_browse(HMD);
        for n in registrations {
            if let Ok(rx) = daemon.unregister(&n) {
                let _ = rx.recv_timeout(Duration::from_millis(200));
            }
        }
        if let Ok(rx) = daemon.shutdown() {
            let _ = rx.recv_timeout(Duration::from_secs(1));
        }
    }
}
pub fn run(directory: Shared, stop: Arc<AtomicBool>, active: Arc<AtomicBool>) {
    let Ok(me) = Identity::load() else {
        directory.lock().unwrap().status = "DPAPI鍵の読込失敗".into();
        return;
    };
    while !stop.load(Ordering::Acquire) {
        directory.lock().unwrap().refresh = false;
        cycle(&directory, &stop, &active, &me.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_and_dhcp() {
        let nics = driver::parse_nics("5|192.168.1.10|24\n7|10.0.0.2|16\n8|1.2.3.4|24");
        assert_eq!(nics.len(), 2);
        let n = &nics[0];
        assert_eq!(broadcast(n).unwrap().to_string(), "192.168.1.255");
        let id = "a".repeat(64);
        let new_id = "b".repeat(64);
        let ip = "192.168.1.11".parse().unwrap();
        let line = format!("QHM2|{id}|Quest|abc|ready|1");
        assert!(response(&line, "old", ip, n).is_none());
        assert!(response(&line, "abc", nics[1].ip, n).is_none());
        assert!(response(&line.replace("QHM2", "QHM1"), "abc", ip, n).is_none());
        let mut d = Directory::default();
        d.pins.push((id.clone(), "Quest".into()));
        d.update("one".into(), vec![response(&line, "abc", ip, n).unwrap()]);
        assert!(d.peers()[0].saved);
        d.update("one".into(), vec![]);
        assert!(d.peers()[0].ip.is_unspecified());
        d.update(
            "one".into(),
            vec![peer(ip, &new_id, "Quest", "1", "ready").unwrap()],
        );
        d.update(
            "two".into(),
            vec![peer(nics[1].ip, &id, "Quest", "1", "ready").unwrap()],
        );
        assert_eq!(d.peers().len(), 2);
        assert_eq!(d.peers().iter().find(|p| p.saved).unwrap().ip, nics[1].ip);
        d.pins.clear();
        assert!(!d.peers().iter().any(|p| p.saved));
    }
}

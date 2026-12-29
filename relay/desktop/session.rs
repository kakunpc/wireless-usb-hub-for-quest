use crate::driver::{self, Driver};
use quest_relay::{
    transport::{self, Meter},
    Codec, BLOCK, HEADER, RECORD,
};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
    Arc,
};
use std::time::{Duration, Instant};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetBestInterface, GetIfEntry2, MIB_IF_ROW2};

type Result<T> = std::result::Result<T, &'static str>;
const WAIT: Duration = Duration::from_secs(5);
const NOT_FOUND: &str = "旧型VIVE Facial Trackerが1台だけ共有されていることを確認してください";
const IO_ERROR: &str = "Questに接続できません。IPv4、許可PC、共有状態と転送方式を確認してください";

pub fn address(text: &str) -> Option<Ipv4Addr> {
    text.parse::<Ipv4Addr>().ok().filter(Ipv4Addr::is_private)
}

fn tracker(reply: &[u8]) -> Option<String> {
    if reply.len() != 324
        || reply[..12] != [1, 17, 0, 5, 0, 0, 0, 0, 0, 0, 0, 1]
        || reply[312..316] != [0x0b, 0xb4, 0x03, 0x21]
    {
        return None;
    }
    let bus = u32::from_be_bytes(reply[300..304].try_into().ok()?);
    let dev = u32::from_be_bytes(reply[304..308].try_into().ok()?);
    if !(1..=65535).contains(&bus) || !(1..=65535).contains(&dev) {
        return None;
    }
    let id = format!("{bus}-{dev}");
    let mut expected = [0; 32];
    expected[..id.len()].copy_from_slice(id.as_bytes());
    (reply[268..300] == expected && (1..=32).contains(&reply[323])).then_some(id)
}

fn remote(addr: SocketAddr) -> io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&addr, WAIT)?;
    stream.set_read_timeout(Some(WAIT))?;
    stream.set_write_timeout(Some(WAIT))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

// Read the binary DEVLIST rather than parsing user-controlled product strings.
fn list(addr: SocketAddr, method: u8) -> Result<String> {
    fn operation(addr: SocketAddr, method: u8) -> io::Result<Vec<u8>> {
        let mut s = remote(addr)?;
        let request = [1, 17, 0x80, 5, 0, 0, 0, 0];
        let mut response = Vec::with_capacity(452);
        let deadline = Instant::now() + WAIT;
        let exact = |s: &mut TcpStream, mut dst: &mut [u8]| -> io::Result<()> {
            while !dst.is_empty() {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                s.set_read_timeout(Some(remaining))?;
                let n = s.read(dst)?;
                if n == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                dst = &mut dst[n..];
            }
            Ok(())
        };
        if method == 0 {
            s.write_all(&request)?;
            response.resize(324, 0);
            exact(&mut s, &mut response)?;
            let rest = usize::from(response[323]) * 4;
            if rest > 128 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            response.resize(324 + rest, 0);
            exact(&mut s, &mut response[324..])?;
        } else {
            let mut wire = [0; RECORD];
            let mut decoded = [0; BLOCK];
            let len = Codec::new(method.into(), true)?.encode(&request, &mut wire)?;
            s.write_all(&wire[..len])?;
            let mut rx = Codec::new(method.into(), false)?;
            while response.len() < 324 || response.len() < 324 + usize::from(response[323]) * 4 {
                exact(&mut s, &mut wire[..HEADER])?;
                let len = HEADER + rx.body(&wire)?;
                exact(&mut s, &mut wire[HEADER..len])?;
                let n = rx.decode(&wire[..len], &mut decoded)?;
                if response.len() + n > 452 {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                response.extend_from_slice(&decoded[..n]);
            }
        }
        Ok(response)
    }
    let bytes = operation(addr, method).map_err(|_| IO_ERROR)?;
    if bytes.len() != 324 + usize::from(bytes[323]) * 4 {
        return Err(NOT_FOUND);
    }
    tracker(&bytes[..324]).ok_or(NOT_FOUND)
}

struct Tunnel {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    meter: Arc<Meter>,
    endpoint: SocketAddr,
}

impl Tunnel {
    fn start(addr: SocketAddr, method: u8, pin: Option<String>) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| IO_ERROR)?;
        listener.set_nonblocking(true).map_err(|_| IO_ERROR)?;
        let endpoint = listener.local_addr().map_err(|_| IO_ERROR)?;
        let meter = Arc::new(Meter::default());
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let counts = meter.clone();
        let thread = std::thread::spawn(move || {
            let start = Instant::now();
            while !flag.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(30) {
                match listener.accept() {
                    Ok((local, peer)) if peer.ip() == Ipv4Addr::LOCALHOST => {
                        if let Some(id) = pin {
                            let _ = crate::secure::relay(local, addr, id, method, &counts, &flag);
                        } else if let Ok(target) = remote(addr) {
                            let _ = local.set_nonblocking(false);
                            let _ = transport::relay(local, target, method.into(), &flag, &counts);
                        }
                        break;
                    }
                    Err(e) if e.kind() != io::ErrorKind::WouldBlock => break,
                    _ => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            flag.store(true, Ordering::Release);
        });
        Ok(Self {
            stop,
            thread: Some(thread),
            meter,
            endpoint,
        })
    }
}
impl Drop for Tunnel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn received(ip: Ipv4Addr) -> Option<u64> {
    // Direct mode belongs to the kernel driver. Only adapter-wide stats are available.
    unsafe {
        let mut row: MIB_IF_ROW2 = std::mem::zeroed();
        if GetBestInterface(u32::from_ne_bytes(ip.octets()), &mut row.InterfaceIndex) != 0
            || GetIfEntry2(&mut row) != 0
        {
            return None;
        }
        Some(row.InOctets)
    }
}

#[derive(Debug)]
struct Owner {
    port: u8,
    endpoint: SocketAddr,
    busid: String,
}
impl Owner {
    fn matches(&self, output: &str) -> bool {
        let mut entries = output.lines().skip_while(|l| !l.starts_with("Port "));
        let prefix = format!("Port {:02}: device in use at ", self.port);
        let uri = format!("-> usbip://{}/{}", self.endpoint, self.busid);
        entries.next().is_some_and(|l| l.starts_with(&prefix))
            && entries
                .next()
                .is_some_and(|l| l.trim().ends_with("(0bb4:0321)"))
            && entries.next().is_some_and(|l| l.trim() == uri)
            && !entries.any(|l| l.starts_with("Port "))
    }
    fn present(&self) -> Result<bool> {
        let ports = driver::usbip(&["port"]).map_err(|_| "ポート一覧の取得に失敗しました")?;
        let prefix = format!("Port {:02}:", self.port);
        let mut lines = ports.lines().skip_while(|s| !s.starts_with(&prefix));
        let entry = lines.by_ref().take(3).collect::<Vec<_>>().join("\n");
        Ok(self.matches(&entry))
    }
    fn detach(&self) -> Result<()> {
        let port = self.port.to_string();
        // Never use detach-all, or detach a port after a failed/mismatched lookup.
        if !self.present()? {
            return Ok(());
        }
        let current =
            driver::usbip(&["port", &port]).map_err(|_| "切断直前のポート確認に失敗しました")?;
        if !self.matches(&current) {
            return Err("ポートの所有先が変わったため切断を中止しました");
        }
        driver::usbip(&["detach", "-p", &port])
            .map_err(|_| "切断失敗。Quest側で共有を停止してください")?;
        Ok(())
    }
}

pub enum Event {
    Compare(String, Sender<bool>),
    Paired(Result<()>),
    Driver(Driver),
    Connected(u8),
    Meter(String),
    End(Result<()>),
}

pub fn trusted_route(ip: Ipv4Addr) -> Result<()> {
    let mut index = 0;
    if ip.is_private()
        && unsafe { GetBestInterface(u32::from_ne_bytes(ip.octets()), &mut index) } == 0
        && crate::driver::interfaces()?
            .iter()
            .any(|nic| nic.index == index)
    {
        Ok(())
    } else {
        Err("Questへの経路がPrivateまたはドメイン認証済みNICか確認してください")
    }
}

pub fn run(
    ip: Ipv4Addr,
    method: u8,
    pin: Option<String>,
    cancel: Arc<AtomicBool>,
    tx: &Sender<Event>,
) -> Result<()> {
    if method > 2 || !ip.is_private() {
        return Err(IO_ERROR);
    }
    if pin.is_some() {
        trusted_route(ip)?;
    }
    let addr = SocketAddr::from((
        ip,
        if pin.is_some() {
            3242
        } else if method == 0 {
            3240
        } else {
            3241
        },
    ));
    let _client = driver::pin_client().map_err(|_| "usbip-win2のファイルを開けません")?;
    if driver::probe() != Driver::Ready {
        return Err("usbip-win2の検証に失敗しました");
    }
    let busid = if pin.is_some() {
        let query = Tunnel::start(addr, method, pin.clone())?;
        list(query.endpoint, 0).map_err(|_| {
            "認証または一覧取得失敗。鍵・共有先・方式・端末分離・TCP 3242を確認してください"
        })?
    } else {
        list(addr, method)?
    };
    let tunnel = if method == 0 && pin.is_none() {
        None
    } else {
        Some(Tunnel::start(addr, method, pin)?)
    };
    let endpoint = tunnel.as_ref().map_or(addr, |t| t.endpoint);
    let existing = driver::usbip(&["port"])
        .map_err(|_| "ドライバーが応答しません。Windowsの再起動を確認してください")?;
    if existing.contains(&format!("usbip://{endpoint}/{busid}")) {
        return Err("既に別のセッションで接続されています");
    }
    if cancel.load(Ordering::Acquire) {
        return Ok(());
    }
    let result = driver::usbip(&[
        "--tcp-port",
        &endpoint.port().to_string(),
        "attach",
        "--once",
        "--terse",
        "-r",
        &endpoint.ip().to_string(),
        "-b",
        &busid,
    ])
    .map_err(|_| "接続失敗。Questの共有状態を確認してください")?;
    let port = result
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|v| *v != 0)
        .ok_or("ポートを特定できません。Questで共有を停止してください")?;
    let owner = Owner {
        port,
        endpoint,
        busid,
    };
    let mut prev = if tunnel.is_none() {
        received(ip).unwrap_or_default()
    } else {
        0
    };
    let mut last = Instant::now();
    let mut first = true;
    loop {
        let mut present = owner.present();
        for _ in 0..2 {
            if matches!(present, Ok(true)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
            present = owner.present();
        }
        if !present? {
            return Err("対象ポートが消失または変更されました。Questの共有状態を確認してください");
        }
        if first {
            let _ = tx.send(Event::Connected(port));
            first = false;
        }
        for _ in 0..20 {
            if cancel.load(Ordering::Acquire)
                || tunnel
                    .as_ref()
                    .is_some_and(|t| t.stop.load(Ordering::Acquire))
            {
                return owner.detach();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let (count, label, ratio) = if let Some(t) = &tunnel {
            let raw = t.meter.raw.load(Ordering::Relaxed);
            let wire = t.meter.wire.load(Ordering::Relaxed);
            (wire, "受信", 100.0 * wire as f64 / raw.max(1) as f64)
        } else {
            (received(ip).unwrap_or(prev), "NIC全体の受信", 100.0)
        };
        let mbps = count.saturating_sub(prev) as f64 * 8e-6 / last.elapsed().as_secs_f64();
        last = Instant::now();
        prev = count;
        if tx
            .send(Event::Meter(format!(
                "{label}  {mbps:.2} Mbps     転送量 / 元データ  {ratio:.1}%"
            )))
            .is_err()
        {
            return owner.detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ownership() {
        let owner = Owner {
            port: 2,
            endpoint: "127.0.0.1:51002".parse().unwrap(),
            busid: "1-2".into(),
        };
        let info="Port 02: device in use at high speed\r\n  HTC : camera (0bb4:0321)\r\n -> usbip://127.0.0.1:51002/1-2\r\n";
        assert!(owner.matches(info));
        for (a, b) in [
            ("02: ", "12: "),
            ("51002", "51001"),
            ("0321", "0322"),
            ("1-2", "1-21"),
            ("127.", "128."),
        ] {
            assert!(!owner.matches(&info.replace(a, b)));
        }
    }
    #[test]
    fn list_on_all_transports() {
        for method in 0..=2 {
            let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let addr = server.local_addr().unwrap();
            let t = std::thread::spawn(move || {
                let (mut stream, _) = server.accept().unwrap();
                stream.set_read_timeout(Some(WAIT)).unwrap();
                let mut packet = [0; 328];
                packet[..12].copy_from_slice(&[1, 17, 0, 5, 0, 0, 0, 0, 0, 0, 0, 1]);
                packet[312..316].copy_from_slice(&[11, 180, 3, 33]);
                packet[268..271].copy_from_slice(b"1-2");
                packet[303] = 1;
                packet[307] = 2;
                packet[323] = 1;
                let mut request = [0; 8];
                if method == 0 {
                    stream.read_exact(&mut request).unwrap();
                    stream.write_all(&packet).unwrap();
                } else {
                    let mut wire = [0; RECORD];
                    let mut decoded = [0; BLOCK];
                    stream.read_exact(&mut wire[..HEADER + 8]).unwrap();
                    let mut rx = Codec::new(method.into(), false).unwrap();
                    assert_eq!(rx.decode(&wire[..HEADER + 8], &mut decoded).unwrap(), 8);
                    request.copy_from_slice(&decoded[..8]);
                    let mut tx = Codec::new(method.into(), true).unwrap();
                    for chunk in packet.chunks(123) {
                        let n = tx.encode(chunk, &mut wire).unwrap();
                        stream.write_all(&wire[..n]).unwrap();
                    }
                }
                assert_eq!(request, [1, 17, 128, 5, 0, 0, 0, 0]);
            });
            assert_eq!(list(addr, method).unwrap(), "1-2");
            t.join().unwrap();
        }
    }
    #[test]
    fn list_is_strict() {
        let mut packet = [0; 324];
        packet[..12].copy_from_slice(&[1, 17, 0, 5, 0, 0, 0, 0, 0, 0, 0, 1]);
        packet[312..316].copy_from_slice(&[0x0b, 0xb4, 3, 0x21]);
        packet[268..271].copy_from_slice(b"1-2");
        packet[303] = 1;
        packet[307] = 2;
        packet[323] = 1;
        assert_eq!(tracker(&packet).as_deref(), Some("1-2"));
        for i in [0, 1, 3, 7, 11, 268, 271, 303, 307, 312, 315, 323] {
            packet[i] ^= 1;
            assert!(tracker(&packet).is_none());
            packet[i] ^= 1;
        }
        assert!(address("192.168.1.10").is_some());
        for invalid in ["example", "127.0.0.1", "1.2.3.4", "10.0.0.300"] {
            assert!(address(invalid).is_none());
        }
    }
}

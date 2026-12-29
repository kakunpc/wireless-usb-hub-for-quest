use quest_relay::{Codec, BLOCK, HEADER, RECORD};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(5);

struct Stats {
    name: &'static str,
    start: Instant,
    last: Instant,
    plain: u64,
    wire: u64,
    codec_time: Duration,
}

impl Stats {
    fn new(name: &'static str) -> Self {
        let start = Instant::now();
        Self {
            name,
            start,
            last: start,
            plain: 0,
            wire: 0,
            codec_time: Duration::ZERO,
        }
    }
    fn add(&mut self, plain: usize, wire: usize, elapsed: Duration) {
        self.plain += plain as u64;
        self.wire += wire as u64;
        self.codec_time += elapsed;
        if self.last.elapsed().as_secs() >= 2 {
            self.report();
            self.last = Instant::now();
        }
    }
    fn report(&self) {
        if self.plain != 0 {
            let time = self.start.elapsed().as_secs_f64().max(1e-6);
            eprintln!(
                "{} raw={} wire={} ratio={:.2}% wire={:.2} Mbps local_codec={:.3} ms",
                self.name,
                self.plain,
                self.wire,
                100.0 * self.wire as f64 / self.plain as f64,
                self.wire as f64 * 8e-6 / time,
                self.codec_time.as_secs_f64() * 1000.0
            );
        }
    }
}
impl Drop for Stats {
    fn drop(&mut self) {
        self.report();
    }
}

// No buffering beyond one record. Also cap elapsed time across short reads.
fn check(start: Instant) -> io::Result<()> {
    if start.elapsed() >= DEADLINE {
        Err(ErrorKind::TimedOut.into())
    } else {
        Ok(())
    }
}

fn fill(mut input: &TcpStream, mut buf: &mut [u8], start: Instant) -> io::Result<()> {
    while !buf.is_empty() {
        check(start)?;
        let n = input.read(buf)?;
        if n == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        buf = &mut buf[n..];
    }
    check(start)
}

fn send(mut output: &TcpStream, mut buf: &[u8]) -> io::Result<()> {
    let start = Instant::now();
    while !buf.is_empty() {
        check(start)?;
        let n = output.write(buf)?;
        if n == 0 {
            return Err(ErrorKind::WriteZero.into());
        }
        buf = &buf[n..];
    }
    check(start)
}

// Winsock shutdown does not always interrupt a read already in flight.
fn idle_read(mut s: &TcpStream, buf: &mut [u8], stopped: &AtomicBool) -> io::Result<usize> {
    let start = Instant::now();
    while !stopped.load(Ordering::Acquire) {
        match s.read(buf) {
            Err(e)
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
                    && start.elapsed() < Duration::from_secs(125) =>
            {
                continue
            }
            result => return result,
        }
    }
    Ok(0)
}

fn upload(
    local: &TcpStream,
    remote: &TcpStream,
    method: i32,
    stopped: &AtomicBool,
) -> io::Result<()> {
    let mut stats = Stats::new("PC->Quest encode");
    let mut encoder = Codec::new(method, true)?;
    let mut data = [0; BLOCK];
    let mut wire = [0; RECORD];
    loop {
        let n = idle_read(local, &mut data, stopped)?;
        if n == 0 {
            return Ok(());
        }
        let begin = Instant::now();
        let size = encoder.encode(&data[..n], &mut wire)?;
        stats.add(n, size, begin.elapsed());
        send(remote, &wire[..size])?;
    }
}

fn download(
    remote: &TcpStream,
    local: &TcpStream,
    method: i32,
    stopped: &AtomicBool,
) -> io::Result<()> {
    let mut stats = Stats::new("Quest->PC decode");
    let mut decoder = Codec::new(method, false)?;
    let mut window = Instant::now();
    let (mut records, mut bytes) = (0usize, 0usize);
    let mut wire = [0; RECORD];
    let mut data = [0; BLOCK];
    loop {
        if idle_read(remote, &mut wire[..1], stopped)? == 0 {
            return Ok(());
        }
        let start = Instant::now();
        fill(remote, &mut wire[1..HEADER], start)?;
        let size = HEADER + decoder.body(&wire)?;
        fill(remote, &mut wire[HEADER..size], start)?;
        let begin = Instant::now();
        let n = decoder.decode(&wire[..size], &mut data)?;
        if window.elapsed() >= Duration::from_secs(1) {
            window = Instant::now();
            records = 0;
            bytes = 0;
        }
        records += 1;
        bytes += n;
        if records > 65536 || bytes > 256 * 1024 * 1024 {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "tunnel receive rate exceeded",
            ));
        }
        stats.add(n, size, begin.elapsed());
        send(local, &data[..n])?;
    }
}

fn bridge(local: TcpStream, remote: TcpStream, method: i32) -> io::Result<()> {
    for stream in [&local, &remote] {
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_secs(1)))?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    }
    let stopped = AtomicBool::new(false);
    let close = || {
        stopped.store(true, Ordering::Release);
        let _ = local.shutdown(Shutdown::Both);
        let _ = remote.shutdown(Shutdown::Both);
    };
    std::thread::scope(|scope| {
        let up = std::thread::Builder::new().spawn_scoped(scope, || {
            let result = upload(&local, &remote, method, &stopped);
            close();
            result
        })?;
        let down = download(&remote, &local, method, &stopped);
        close();
        down.and(
            up.join()
                .map_err(|_| io::Error::other("upload thread failed"))?,
        )
    })
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let usage = || {
        io::Error::new(
            ErrorKind::InvalidInput,
            "quest-relay <Quest IPv4> <lz4|zstd>",
        )
    };
    if args.len() != 3 {
        return Err(usage());
    }
    let ip = args[1].parse::<Ipv4Addr>().map_err(|_| usage())?;
    if ip.is_loopback() || ip.octets()[0] == 0 || ip.octets()[0] >= 224 {
        return Err(usage());
    }
    let method = match args[2].as_str() {
        "lz4" => 1,
        "zstd" => 2,
        _ => return Err(usage()),
    };
    let quest = SocketAddr::from((ip, 3241));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 3240))?;
    eprintln!("127.0.0.1:3240 -> {quest} ({})  Ctrl+C to quit", args[2]);
    for stream in listener.incoming() {
        let local = stream?;
        if let Err(err) = TcpStream::connect_timeout(&quest, DEADLINE)
            .and_then(|remote| bridge(local, remote, method))
        {
            eprintln!("session ended: {err}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

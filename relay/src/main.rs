use quest_relay::transport::bridge;
#[cfg(test)]
use quest_relay::{Codec, BLOCK, HEADER, RECORD};
use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;
#[cfg(test)]
use std::{
    io::{Read, Write},
    net::Shutdown,
};
const DEADLINE: Duration = Duration::from_secs(5);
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

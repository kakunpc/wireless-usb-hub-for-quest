use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::thread;

fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let peer = listener.accept().unwrap().0;
    for s in [&client, &peer] {
        s.set_read_timeout(Some(DEADLINE)).unwrap();
        s.set_write_timeout(Some(DEADLINE)).unwrap();
    }
    (client, peer)
}

#[test]
fn boundaries_and_corruption() {
    for m in [1, 2] {
        let mut enc = Codec::new(m, true).unwrap();
        let mut dec = Codec::new(m, false).unwrap();
        let mut out = [0; BLOCK];
        let mut wire = [0; RECORD];
        let mut data = [0; BLOCK];
        let mut x = 321u32;
        for b in &mut data {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(enc.encode(&[], &mut wire).is_err());
        assert!(enc.encode(&[0; BLOCK + 1], &mut wire).is_err());
        let len = enc.encode(&data, &mut wire).unwrap();
        assert_eq!(len, RECORD);
        assert_eq!(wire[6], 1);
        for (index, value) in [
            (4, 2),
            (5, 3 - m as u8),
            (6, 2),
            (7, 1),
            (8, 65),
            (10, 65),
            (15, 1),
        ] {
            let mut invalid = wire;
            invalid[index] = value;
            assert!(dec.body(&invalid).is_err());
        }
        let mut bomb = wire;
        bomb[6] = 0;
        bomb[10..12].copy_from_slice(&1u16.to_be_bytes());
        assert!(dec.body(&bomb).is_err());
        assert!(dec.decode(&wire[..len - 1], &mut out).is_err());
        assert_eq!(dec.decode(&wire, &mut out).unwrap(), BLOCK);
        assert_eq!(data, out);
        for n in [1, 63, 64, 1024, BLOCK - 1, BLOCK] {
            let size = enc.encode(&data[..n], &mut wire).unwrap();
            assert_eq!(dec.decode(&wire[..size], &mut out).unwrap(), n);
            assert_eq!(out[..n], data[..n]);
        }
    }
}

#[test]
fn fragmented_and_coalesced_tcp() {
    for m in [1, 2] {
        let (mut client, local) = pair();
        let (remote, mut server) = pair();
        let worker = thread::spawn(move || bridge(local, remote, m));
        let mut codec = Codec::new(m, true).unwrap();
        let mut buf = [0; RECORD];
        let mut input = Vec::new();
        let mut expected = Vec::new();
        for n in [8, 48, 1, BLOCK, 1234] {
            let bytes = vec![n as u8; n];
            let k = codec.encode(&bytes, &mut buf).unwrap();
            input.extend_from_slice(&buf[..k]);
            expected.extend_from_slice(&bytes);
        }
        for b in &input[..31] {
            server.write_all(&[*b]).unwrap();
        }
        server.write_all(&input[31..]).unwrap();
        let mut result = vec![0; expected.len()];
        client.read_exact(&mut result).unwrap();
        assert_eq!(result, expected);
        client.write_all(&result).unwrap();
        let mut decoder = Codec::new(m, false).unwrap();
        let mut decoded = Vec::new();
        while decoded.len() < result.len() {
            server.read_exact(&mut buf[..HEADER]).unwrap();
            let size = HEADER + decoder.body(&buf).unwrap();
            server.read_exact(&mut buf[HEADER..size]).unwrap();
            let mut block = [0; BLOCK];
            let n = decoder.decode(&buf[..size], &mut block).unwrap();
            decoded.extend_from_slice(&block[..n]);
        }
        assert_eq!(decoded, result);
        server.write_all(&input[..4]).unwrap();
        server.shutdown(Shutdown::Write).unwrap();
        assert!(worker.join().unwrap().is_err());
    }
}

fn exercise(path: &str, method: i32) -> io::Result<Vec<u8>> {
    let mut child = Command::new(path)
        .arg(method.to_string())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line)?;
    let port = line.trim().parse::<u16>().unwrap();
    let mut transcript = Vec::new();
    for op in [5, 3] {
        let remote = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        let (mut client, worker) = if method == 0 {
            (remote, None)
        } else {
            let (client, local) = pair();
            (
                client,
                Some(thread::spawn(move || bridge(local, remote, method))),
            )
        };
        client.set_read_timeout(Some(DEADLINE))?;
        client.write_all(&[1, 17, 128, op, 0, 0, 0, 0])?;
        if op == 5 {
            let mut list = [0; 328];
            client.read_exact(&mut list)?;
            assert_eq!(&list[8..12], &1u32.to_be_bytes());
            transcript.extend_from_slice(&list);
        } else {
            let mut id = [0; 32];
            id[..3].copy_from_slice(b"1-2");
            client.write_all(&id)?;
            let mut reply = [0; 320];
            client.read_exact(&mut reply)?;
            assert_eq!(&reply[..8], &[1, 17, 0, 3, 0, 0, 0, 0]);
            transcript.extend_from_slice(&reply);
            // OUT payload spans multiple records, IN, then late unlink.
            let mut cmds = Vec::new();
            for dir in [0, 1] {
                let mut h = [0; 48];
                h[3] = 1;
                h[7] = dir + 1;
                h[15] = dir;
                h[19] = 1;
                h[24..28].copy_from_slice(&40000u32.to_be_bytes());
                cmds.extend_from_slice(&h);
                if dir == 0 {
                    cmds.extend_from_slice(&[9; 40000]);
                }
            }
            let mut unlink = [0; 48];
            unlink[3] = 2;
            unlink[7] = 3;
            unlink[23] = 1;
            client.write_all(&cmds)?;
            for i in 1..=3 {
                if i == 3 {
                    client.write_all(&unlink)?;
                }
                let mut ret = [0; 48];
                client.read_exact(&mut ret)?;
                assert_eq!(ret[3], if i == 3 { 4 } else { 3 });
                assert_eq!(ret[7], i);
                assert_eq!(&ret[20..24], &[0; 4]);
                transcript.extend_from_slice(&ret);
                if i == 2 {
                    assert_eq!(&ret[24..28], &40000u32.to_be_bytes());
                    let mut body = vec![0; 40000];
                    client.read_exact(&mut body)?;
                    assert!(body.iter().all(|&x| x == 0x5a));
                    transcript.extend_from_slice(&body);
                }
            }
        }
        drop(client);
        if let Some(t) = worker {
            t.join().unwrap()?;
        }
    }
    assert!(child.wait()?.success());
    Ok(transcript)
}

#[test]
#[ignore = "requires the Linux usbfs fixture from tests/run.sh"]
fn usbip_direct_and_relay_match() {
    let path = std::env::var("Q_FIXTURE").unwrap();
    let direct = exercise(&path, 0).unwrap();
    for m in [1, 2] {
        assert_eq!(direct, exercise(&path, m).unwrap());
    }
}

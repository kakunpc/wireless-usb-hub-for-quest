use crate::{
    identity::{self, Identity},
    session::Event,
};
use quest_relay::{transport::Meter, Codec, BLOCK, HEADER, RECORD};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
    ClientConfig, DigitallySignedStruct, SignatureScheme,
};
use std::{
    io,
    net::SocketAddr,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::{client::TlsStream, TlsConnector};
// Explicit ring backend for TLS 1.3 / P-256 interop with Android Keystore.
#[allow(deprecated)] // rustls 0.23 flags providers without post-quantum key exchange.
pub(super) fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

const LIMIT: Duration = Duration::from_secs(5);
const IDLE: Duration = Duration::from_secs(125);

// Trust only the full paired leaf fingerprint. The first-contact exception
// is restricted to the confirmation exchange; it never forwards USB data.
#[derive(Debug, Clone)]
pub enum Trust {
    Enroll(Option<String>),
    Pinned(String),
}
impl ServerCertVerifier for Trust {
    fn verify_server_cert(
        &self,
        end: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let id = identity::fingerprint(end.as_ref());
        let matched = match self {
            Self::Enroll(None) => true,
            Self::Enroll(Some(pin)) | Self::Pinned(pin) => pin == &id,
        };
        if !matched || !chain.is_empty() {
            return Err(rustls::Error::General("unrecognized certificate".into()));
        }
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 required".into()))
    }
    fn verify_tls13_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            msg,
            cert,
            sig,
            &provider().signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}

pub fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

pub(super) async fn open(
    addr: SocketAddr,
    me: &Identity,
    trust: Trust,
    method: u8,
) -> io::Result<(TlsStream<TcpStream>, String)> {
    if !matches!(
        (&trust, method),
        (Trust::Enroll(_), 4) | (Trust::Pinned(_), 0..=2)
    ) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let client = ClientConfig::builder_with_provider(Arc::new(provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(trust))
        .with_client_auth_cert(
            vec![CertificateDer::from(me.cert.clone())],
            PrivatePkcs8KeyDer::from(me.key.to_vec()).into(),
        )
        .map_err(io::Error::other)?;
    let tcp = TcpStream::connect(addr).await?;
    tcp.set_nodelay(true)?;
    let mut tls = TlsConnector::from(Arc::new(client))
        .connect(ServerName::try_from("quest-usb.local").unwrap(), tcp)
        .await
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let cert = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let id = identity::fingerprint(cert.as_ref());
    tls.write_all(&[b'Q', b'T', 2, method]).await?;
    tls.flush().await?;
    if tls.read_u8().await? != 1 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok((tls, id))
}

pub fn pair(
    addr: SocketAddr,
    expected: Option<String>,
    tx: &Sender<Event>,
    stop: &AtomicBool,
) -> Result<(), &'static str> {
    let check = || {
        if stop.load(Ordering::Acquire) {
            Err("登録を中止しました")
        } else {
            Ok(())
        }
    };
    check()?;
    let me = Identity::load().map_err(|_| "PCの保護鍵を読み込めません")?;
    let rt = runtime().map_err(|_| "TLS初期化失敗")?;
    let (mut tls, id) = rt
        .block_on(async { timeout(LIMIT, open(addr, &me, Trust::Enroll(expected), 4)).await })
        .map_err(|_| {
            "応答なし。Questで登録待機を開始し、端末分離・VPN・TCP 3242を確認してください"
        })?
        .map_err(|e| match e.kind(){
            io::ErrorKind::ConnectionRefused => "P1 QuestがTCP 3242を受け付けません。先にQuestで「初回ペアリングを待つ」を押してください",
            io::ErrorKind::InvalidData => "P2 TLS認証失敗。Questの表示と選択した端末IDを確認してください",
            io::ErrorKind::ConnectionReset|io::ErrorKind::UnexpectedEof|io::ErrorKind::PermissionDenied => "P3 登録応答前に切断。Questの表示、登録済みPC、両アプリの版を確認してください",
            _ => "P4 通信失敗。Questの待機画面とWi-Fiを確認してください",
        })?;
    if identity::saved().iter().any(|(key, _)| *key == id) {
        return Err("既に登録済みです。再登録は双方の登録削除後に行ってください");
    }
    let (approve, answer) = mpsc::channel();
    let label = identity::label(&me.id);
    let code = format!("PC  {}\nQuest  {}", &me.id[..16], &id[..16]);
    check()?;
    tx.send(Event::Compare(code, approve)).map_err(|_| "終了")?;
    if answer.recv_timeout(Duration::from_secs(70)) != Ok(true) {
        return Err("登録をキャンセルしました");
    }
    check()?;
    let name = rt
        .block_on(async {
            let exchange = timeout(Duration::from_secs(75), async {
                tls.write_u8(1).await?;
                tls.write_u8(label.len() as u8).await?;
                tls.write_all(label.as_bytes()).await?;
                tls.flush().await?;
                if tls.read_u8().await? != 1 {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                let len = tls.read_u8().await? as usize;
                if !(1..=24).contains(&len) {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                let mut buf = vec![0; len];
                tls.read_exact(&mut buf).await?;
                String::from_utf8(buf).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))
            });
            tokio::select! {
                result = exchange => result,
                _ = async {
                    while !stop.load(Ordering::Acquire) {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                } => Ok(Err(io::ErrorKind::Interrupted.into())),
            }
        })
        .map_err(|_| "照合時間切れ")?
        .map_err(|_| {
            "Questの承認を受信できません。Questで先に承認し、画面を閉じずに再試行してください"
        })?;
    check()?;
    identity::remember(&id, &name)
        .map_err(|_| "PCで保存失敗。登録上限32台と保存先の書き込み権限を確認してください")?;
    let ack = rt.block_on(async {
        timeout(LIMIT, async {
            tls.write_u8(2).await?;
            tls.flush().await?;
            tls.read_u8().await
        })
        .await
    });
    if !matches!(ack, Ok(Ok(2))) {
        identity::forget(&id).map_err(|_| "完了確認失敗。PC側の仮登録を削除してください")?;
        return Err(
            "Questの保存完了を確認できません。Questに登録が残った場合は削除して再試行してください",
        );
    }
    Ok(())
}

pub(super) async fn stream(
    local: TcpStream,
    tls: TlsStream<TcpStream>,
    method: u8,
    counts: &Meter,
    stop: &AtomicBool,
) -> io::Result<()> {
    let (mut client_in, mut client_out) = local.into_split();
    let (mut input, mut output) = tokio::io::split(tls);
    let upload = async {
        let mut raw = [0; BLOCK];
        let mut wire = [0; RECORD];
        let mut enc = if method == 0 {
            None
        } else {
            Some(Codec::new(method.into(), true)?)
        };
        loop {
            let n = timeout(IDLE, client_in.read(&mut raw)).await??;
            if n == 0 {
                return Ok(());
            }
            let bytes = if let Some(c) = &mut enc {
                let len = c.encode(&raw[..n], &mut wire)?;
                &wire[..len]
            } else {
                &raw[..n]
            };
            timeout(LIMIT, async {
                output.write_all(bytes).await?;
                output.flush().await
            })
            .await??;
        }
    };
    let download = async {
        let mut raw = [0; BLOCK];
        let mut wire = [0; RECORD];
        let mut dec = if method == 0 {
            None
        } else {
            Some(Codec::new(method.into(), false)?)
        };
        let (mut window, mut records, mut bytes) = (Instant::now(), 0usize, 0usize);
        loop {
            let (n, k) = if let Some(c) = &mut dec {
                if timeout(IDLE, input.read(&mut wire[..1])).await?? == 0 {
                    return Ok(());
                }
                let size = timeout(LIMIT, async {
                    input.read_exact(&mut wire[1..HEADER]).await?;
                    let size = HEADER + c.body(&wire)?;
                    input.read_exact(&mut wire[HEADER..size]).await?;
                    Ok::<usize, io::Error>(size)
                })
                .await??;
                (c.decode(&wire[..size], &mut raw)?, size)
            } else {
                let n = timeout(IDLE, input.read(&mut raw)).await??;
                if n == 0 {
                    return Ok(());
                }
                (n, n)
            };
            if window.elapsed() >= Duration::from_secs(1) {
                window = Instant::now();
                records = 0;
                bytes = 0;
            }
            records += 1;
            bytes += n;
            if records > 65536 || bytes > 256 * 1024 * 1024 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            timeout(LIMIT, client_out.write_all(&raw[..n])).await??;
            counts.raw.fetch_add(n as u64, Ordering::Relaxed);
            counts.wire.fetch_add(k as u64, Ordering::Relaxed);
        }
    };
    let cancel = async {
        while !stop.load(Ordering::Acquire) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {r=upload=>r,r=download=>r,_=cancel=>Ok(())}
}

pub fn relay(
    local: std::net::TcpStream,
    addr: SocketAddr,
    pin: String,
    method: u8,
    counts: &Meter,
    stop: &AtomicBool,
) -> io::Result<()> {
    if !identity::saved().iter().any(|(id, _)| *id == pin) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let me = Identity::load()?;
    local.set_nonblocking(true)?;
    local.set_nodelay(true)?;
    runtime()?.block_on(async {
        let (tls, _) = timeout(LIMIT, open(addr, &me, Trust::Pinned(pin), method)).await??;
        stream(TcpStream::from_std(local)?, tls, method, counts, stop).await
    })
}

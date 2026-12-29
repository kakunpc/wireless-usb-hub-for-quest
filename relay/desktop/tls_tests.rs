use super::identity::Identity;
use super::secure::*;
use quest_relay::transport::Meter;
use rustls::{
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    server::WebPkiClientVerifier,
    RootCertStore, ServerConfig,
};
use std::sync::{atomic::AtomicBool, Arc};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_rustls::TlsAcceptor;

fn server(quest: &Identity, pc: &Identity) -> TlsAcceptor {
    let crypto = Arc::new(provider());
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(pc.cert.clone())).unwrap();
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), crypto.clone())
        .build()
        .unwrap();
    let config = ServerConfig::builder_with_provider(crypto)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_client_cert_verifier(verifier)
        .with_single_cert(
            vec![CertificateDer::from(quest.cert.clone())],
            PrivatePkcs8KeyDer::from(quest.key.to_vec()).into(),
        )
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

#[test]
fn authenticated_duplex() {
    runtime().unwrap().block_on(async {
        let pc = Identity::generate().unwrap();
        let quest = Identity::generate().unwrap();
        let impostor = Identity::generate().unwrap();
        let host = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = host.local_addr().unwrap();
        // Same IP and listener, different server or client certificate.
        for (s, c) in [(&impostor, &pc), (&quest, &impostor)] {
            let srv = server(s, &pc);
            let accept = async {
                let (tcp, _) = host.accept().await.unwrap();
                let _ = srv.accept(tcp).await;
            };
            let (out, ()) = tokio::join!(open(addr, c, Trust::Pinned(quest.id.clone()), 0), accept);
            assert!(out.is_err());
        }
        assert!(open(addr, &pc, Trust::Enroll(None), 1).await.is_err());
        assert!(open(addr, &pc, Trust::Pinned(quest.id.clone()), 3)
            .await
            .is_err());
        for mode in 0..=2 {
            let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut consumer = TcpStream::connect(local.local_addr().unwrap())
                .await
                .unwrap();
            let (internal, _) = local.accept().await.unwrap();
            let stop = AtomicBool::new(false);
            let meter = Meter::default();
            let worker = async {
                let (tls, id) = open(addr, &pc, Trust::Pinned(quest.id.clone()), mode)
                    .await
                    .unwrap();
                assert_eq!(id, quest.id);
                stream(internal, tls, mode, &meter, &stop).await.unwrap();
            };
            let echo = async {
                let (tcp, _) = host.accept().await.unwrap();
                let mut tls = server(&quest, &pc).accept(tcp).await.unwrap();
                let mut head = [0; 4];
                tls.read_exact(&mut head).await.unwrap();
                assert_eq!(head, [b'Q', b'T', 2, mode]);
                tls.write_all(&[1]).await.unwrap();
                tls.flush().await.unwrap();
                let mut buf = [0; 557];
                while let Ok(k) = tls.read(&mut buf).await {
                    if k == 0
                        || tls.write_all(&buf[..k]).await.is_err()
                        || tls.flush().await.is_err()
                    {
                        break;
                    }
                }
            };
            let verify = async move {
                let data: Vec<_> = (0..100000).map(|i| (i % 223) as u8).collect();
                consumer.write_all(&data).await.unwrap();
                let mut reply = vec![0; data.len()];
                consumer.read_exact(&mut reply).await.unwrap();
                assert_eq!(reply, data);
                drop(consumer);
            };
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                tokio::join!(worker, echo, verify);
            })
            .await
            .unwrap();
            assert_eq!(meter.raw.load(std::sync::atomic::Ordering::Acquire), 100000);
        }
    });
}

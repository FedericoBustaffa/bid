//! Receives handwritten pages and photos from a tablet or phone on the same network, only while it is paired.
//!
//! It listens on one private address, encrypted, and answers only to the secret link in
//! the QR code, which is new at each pairing. It stops by itself when it isn't used.

use http_body_util::{BodyExt, Full, Limited};
use hyper::{body::Bytes, body::Incoming, header, server::conn::http1, service::service_fn, Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::{Deserialize, Serialize};
use std::{
    convert::Infallible,
    fs, io,
    io::Write,
    net::{IpAddr, Ipv4Addr, UdpSocket},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, sync::Semaphore, time::timeout};
use tokio_rustls::{
    rustls::{
        crypto::ring,
        pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
        ServerConfig,
    },
    TlsAcceptor,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const PAGE: &str = include_str!("companion.html");
const POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
/// Always the same, so that a firewall can be told about it.
pub const PORT: u16 = 8443;
const LARGEST: usize = 10_000_000;
/// Without any sign of the tablet, the pairing ends.
const IDLE: Duration = Duration::from_secs(60 * 60);
const CONNECTIONS: usize = 16;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Network {
    pub name: String,
    pub address: Ipv4Addr,
}

/// Something that happened while paired.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum News {
    /// The tablet has the page open.
    Connected,
    /// A page, as a data address. The same id again is a new version of it.
    Page { id: Uuid, picture: String },
    Ended { reason: String },
}

pub struct Pairing {
    pub link: String,
    /// The link as a QR code, in SVG.
    pub code: String,
    stop: CancellationToken,
    listening: Option<tokio::task::JoinHandle<()>>,
}

impl Pairing {
    /// Ends it, and waits until the port is free again.
    pub async fn end(mut self) {
        self.stop.cancel();
        if let Some(listening) = self.listening.take() {
            let _ = listening.await;
        }
    }
}

impl Drop for Pairing {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// The networks a tablet could share with this computer, the main one first. Public
/// addresses are left out: anyone could reach them.
pub fn networks() -> io::Result<Vec<Network>> {
    let mut all: Vec<Network> = if_addrs::get_if_addrs()?
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(address) if address.is_private() => Some(Network { name: i.name, address }),
            _ => None,
        })
        .collect();
    // Sends nothing: it only asks which address would be used.
    let main = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr())).ok();
    all.sort_by_key(|n| Some(IpAddr::V4(n.address)) != main.map(|m| m.ip()));
    Ok(all)
}

fn near(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => a.is_private() || a.is_loopback(),
        IpAddr::V6(_) => false,
    }
}

/// This device's own certificate. It is kept, so that a tablet can recognise it, but never synced.
fn identity(local: &Path) -> Result<ServerConfig, String> {
    let (cert_file, key_file) = (local.join("companion.crt"), local.join("companion.key"));
    let (cert, key) = match (fs::read(&cert_file), fs::read(&key_file)) {
        (Ok(cert), Ok(key)) => (cert, key),
        _ => {
            let make = || -> Result<_, rcgen::Error> {
                let mut params = rcgen::CertificateParams::new(vec!["break-it-down.local".to_string()])?;
                params.distinguished_name.push(rcgen::DnType::CommonName, "Break It Down");
                params.not_before = rcgen::date_time_ymd(2026, 1, 1);
                params.not_after = rcgen::date_time_ymd(2046, 1, 1);
                let key = rcgen::KeyPair::generate()?;
                Ok((params.self_signed(&key)?.der().to_vec(), key.serialize_der()))
            };
            let (cert, key) = make().map_err(|e| format!("The certificate could not be made: {e}"))?;
            let save = || {
                fs::create_dir_all(local)?;
                fs::write(&cert_file, &cert)?;
                private_file(&key_file)?.write_all(&key)
            };
            save().map_err(|e: io::Error| format!("The certificate could not be saved: {e}"))?;
            (cert, key)
        }
    };
    // Deprecated for lacking post-quantum keys. The rest of the app uses it too, and this stays on the local network.
    #[allow(deprecated)]
    let crypto = Arc::new(ring::default_provider());
    ServerConfig::builder_with_provider(crypto)
        .with_safe_default_protocol_versions()
        .and_then(|b| b.with_no_client_auth().with_single_cert(vec![CertificateDer::from(cert)], PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key))))
        .map_err(|e| format!("The certificate doesn't work: {e}"))
}

fn private_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

struct Shared {
    path: String,
    tell: Box<dyn Fn(News) + Send + Sync>,
    last: Mutex<Instant>,
    connected: Mutex<bool>,
}

/// Starts listening, until the pairing is dropped. `tell` hears what happens.
pub async fn pair(local: &Path, address: Ipv4Addr, port: u16, tell: impl Fn(News) + Send + Sync + 'static) -> Result<Pairing, String> {
    if !near(address.into()) {
        return Err(format!("{address} is a public address, so others could reach it. Use a hotspot instead."));
    }
    let tls = TlsAcceptor::from(Arc::new(identity(local)?));
    let listener = TcpListener::bind((address, port)).await.map_err(|e| format!("Can't listen on {address}, port {port}: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let path = format!("/{}", Uuid::new_v4().simple());
    let link = format!("https://{address}:{port}{path}");
    let code = qrcode::QrCode::new(&link).map_err(|e| e.to_string())?;
    let code = code.render::<qrcode::render::svg::Color>().min_dimensions(240, 240).build();
    let shared = Arc::new(Shared { path, tell: Box::new(tell), last: Mutex::new(Instant::now()), connected: Mutex::new(false) });
    let stop = CancellationToken::new();
    tokio::spawn(watch(address, shared.clone(), stop.clone()));
    let listening = Some(tokio::spawn(listen(listener, tls, shared, stop.clone())));
    Ok(Pairing { link, code, stop, listening })
}

/// Ends the pairing when nobody uses it or the computer has left the network.
async fn watch(address: Ipv4Addr, shared: Arc<Shared>, stop: CancellationToken) {
    let reason = loop {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_secs(20)) => {}
        }
        if shared.last.lock().unwrap().elapsed() > IDLE {
            break "The tablet or phone hasn't been used for an hour, so the pairing has ended.";
        }
        if !address.is_loopback() && networks().is_ok_and(|all| all.iter().all(|n| n.address != address)) {
            break "This computer has changed network, so the pairing has ended. Pair again to go on.";
        }
    };
    stop.cancel();
    (shared.tell)(News::Ended { reason: reason.into() });
}

async fn listen(listener: TcpListener, tls: TlsAcceptor, shared: Arc<Shared>, stop: CancellationToken) {
    let room = Arc::new(Semaphore::new(CONNECTIONS));
    loop {
        let accepted = tokio::select! {
            _ = stop.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        let Ok((stream, from)) = accepted else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        // Beyond its limits it drops connections instead of queueing them.
        let Some(place) = room.clone().try_acquire_owned().ok().filter(|_| near(from.ip())) else { continue };
        let (tls, shared, stop) = (tls.clone(), shared.clone(), stop.clone());
        tokio::spawn(async move {
            let _place = place;
            let Ok(Ok(stream)) = timeout(Duration::from_secs(10), tls.accept(stream)).await else { return };
            let service = service_fn(|request| answer(request, &shared));
            let connection = http1::Builder::new().timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(30)).serve_connection(TokioIo::new(stream), service);
            tokio::select! {
                _ = stop.cancelled() => {}
                _ = connection => {}
            }
        });
    }
}

async fn answer(request: Request<Incoming>, shared: &Shared) -> Result<Response<Full<Bytes>>, Infallible> {
    let reply = |status: StatusCode, body: &'static str| {
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CONTENT_SECURITY_POLICY, POLICY)
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::REFERRER_POLICY, "no-referrer")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .body(Full::from(body))
            .expect("a valid answer")
    };
    if !same(request.uri().path(), &shared.path) {
        return Ok(reply(StatusCode::NOT_FOUND, ""));
    }
    *shared.last.lock().unwrap() = Instant::now();
    if !std::mem::replace(&mut *shared.connected.lock().unwrap(), true) {
        (shared.tell)(News::Connected);
    }
    Ok(match *request.method() {
        Method::GET => reply(StatusCode::OK, PAGE),
        // The page asks now and then whether it is still paired.
        Method::HEAD => reply(StatusCode::OK, ""),
        Method::POST => {
            let id = request.uri().query().and_then(|q| Uuid::parse_str(q).ok());
            let body = timeout(Duration::from_secs(30), Limited::new(request.into_body(), LARGEST).collect()).await;
            match (id, body) {
                (Some(id), Ok(Ok(body))) => {
                    let body = body.to_bytes();
                    let kind = match &body[..] {
                        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => "png",
                        [0xff, 0xd8, 0xff, ..] => "jpeg",
                        _ => return Ok(reply(StatusCode::BAD_REQUEST, "")),
                    };
                    use base64::Engine;
                    let picture = format!("data:image/{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(&body));
                    (shared.tell)(News::Page { id, picture });
                    reply(StatusCode::OK, "")
                }
                _ => reply(StatusCode::BAD_REQUEST, ""),
            }
        }
        _ => reply(StatusCode::METHOD_NOT_ALLOWED, ""),
    })
}

/// Takes the same time wherever the first difference is.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |all, (x, y)| all | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    fn start(dir: &Path) -> (tokio::runtime::Runtime, Pairing, Arc<Mutex<Vec<News>>>) {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let news = Arc::new(Mutex::new(Vec::new()));
        let heard = news.clone();
        let pairing = runtime.block_on(pair(dir, Ipv4Addr::LOCALHOST, 0, move |n| heard.lock().unwrap().push(n))).unwrap();
        (runtime, pairing, news)
    }
    fn client() -> reqwest::Client {
        reqwest::Client::builder().danger_accept_invalid_certs(true).no_proxy().timeout(Duration::from_secs(5)).build().unwrap()
    }

    #[test]
    fn only_the_secret_link_works() {
        let dir = tempfile::tempdir().unwrap();
        let (runtime, pairing, news) = start(dir.path());
        assert!(pairing.code.contains("<svg"));
        runtime.block_on(async {
            let http = client();
            let status = |r: reqwest::Response| r.status().as_u16();
            let base = pairing.link.rsplit_once('/').unwrap().0;
            assert_eq!(status(http.get(base).send().await.unwrap()), 404);
            assert_eq!(status(http.get(format!("{base}/{}", Uuid::new_v4().simple())).send().await.unwrap()), 404);
            assert_eq!(status(http.post(format!("{base}/x?{}", Uuid::nil())).body(PNG).send().await.unwrap()), 404);
            assert!(news.lock().unwrap().is_empty(), "strangers aren't heard");
            assert!(reqwest::Client::builder().no_proxy().build().unwrap().get(&pairing.link).send().await.is_err(), "its certificate is its own");
            assert!(http.get(pairing.link.replace("https", "http")).send().await.is_err(), "never unencrypted");

            let page = http.get(&pairing.link).send().await.unwrap();
            assert!(page.headers()["content-security-policy"].to_str().unwrap().contains("default-src 'none'"));
            assert!(page.text().await.unwrap().contains("<main>"));
            let id = Uuid::new_v4();
            let send = |query: String, body: Vec<u8>| http.post(format!("{}?{query}", pairing.link)).body(body).send();
            assert_eq!(status(send(id.to_string(), PNG.to_vec()).await.unwrap()), 200);
            assert_eq!(status(send(id.to_string(), b"\xff\xd8\xff photo".to_vec()).await.unwrap()), 200);
            assert_eq!(status(send(id.to_string(), b"<html>".to_vec()).await.unwrap()), 400);
            assert_eq!(status(send("no".into(), PNG.to_vec()).await.unwrap()), 400);
            // It may cut the connection while the rest is still being sent.
            assert!(send(id.to_string(), vec![0; LARGEST + 1]).await.map_or(true, |r| r.status() == 400));
            let news = news.lock().unwrap();
            assert_eq!(news[0], News::Connected);
            assert!(matches!(&news[1], News::Page { id: i, picture } if *i == id && picture.starts_with("data:image/png;base64,iVBORw0KGgpyZXN0")));
            assert!(matches!(&news[2], News::Page { picture, .. } if picture.starts_with("data:image/jpeg;base64,")));
            assert_eq!(news.len(), 3);
        });
    }

    #[test]
    fn it_stops_with_the_pairing_and_keeps_its_certificate() {
        let dir = tempfile::tempdir().unwrap();
        let (runtime, pairing, _) = start(dir.path());
        let (link, first) = (pairing.link.clone(), fs::read(dir.path().join("companion.crt")).unwrap());
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(dir.path().join("companion.key")).unwrap().permissions()) & 0o777, 0o600);
        let http = client();
        runtime.block_on(async {
            assert!(http.get(&link).send().await.is_ok());
            let port = link.rsplit(':').next().unwrap().split('/').next().unwrap().parse::<u16>().unwrap();
            pairing.end().await;
            assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.is_ok(), "the port is free at once");
            assert!(http.get(&link).send().await.is_err());
        });
        let (_runtime, again, _) = start(dir.path());
        assert_ne!(again.link.rsplit('/').next(), link.rsplit('/').next());
        assert_eq!(fs::read(dir.path().join("companion.crt")).unwrap(), first);
    }

    #[test]
    fn a_silent_device_does_not_block_others() {
        let dir = tempfile::tempdir().unwrap();
        let (runtime, pairing, _) = start(dir.path());
        let place = pairing.link.trim_start_matches("https://").split('/').next().unwrap().to_string();
        let _silent: Vec<_> = (0..5).map(|_| std::net::TcpStream::connect(&place).unwrap()).collect();
        runtime.block_on(async { assert!(client().get(&pairing.link).send().await.is_ok()) });
    }

    #[test]
    fn public_addresses_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let result = runtime.block_on(pair(dir.path(), Ipv4Addr::new(131, 114, 1, 1), 0, |_| {}));
        assert!(result.err().unwrap().contains("public"));
        assert!(near("10.2.3.4".parse().unwrap()) && !near("8.8.8.8".parse().unwrap()));
        assert!(networks().unwrap().iter().all(|n| n.address.is_private()));
    }
}

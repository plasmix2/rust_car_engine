//! The WebSocket link to the rooms server (server/ in this repo, on Cloudflare Workers).
//!
//! The socket lives on its own thread so the game never waits on the network: messages to send go
//! down one channel and what arrives comes back up another.
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use crate::net::{Msg, Transport};

/// Where the rooms server is, first match wins:
/// 1. `server = "..."` in settings.toml next to the game
/// 2. the `APEX_SERVER` environment variable
/// 3. `APEX_SERVER` when the game was built (the release workflow fills it from a GitHub
///    repository variable of the same name)
pub fn server_url(saved: Option<&str>) -> Option<String> {
    let pick = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    pick(saved.map(str::to_string)).or_else(|| pick(std::env::var("APEX_SERVER").ok())).or_else(|| pick(option_env!("APEX_SERVER").map(str::to_string)))
}

/// The socket address for creating a room (`code` None) or joining one.
/// "https://x.workers.dev" -> "wss://x.workers.dev/create"; a bare host gets wss://.
pub fn room_url(server: &str, code: Option<&str>) -> String {
    let s = server.trim().trim_end_matches('/');
    let base = if let Some(r) = s.strip_prefix("https://") {
        format!("wss://{r}")
    } else if let Some(r) = s.strip_prefix("http://") {
        format!("ws://{r}")
    } else if s.starts_with("wss://") || s.starts_with("ws://") {
        s.to_string()
    } else {
        format!("wss://{s}")
    };
    match code {
        Some(c) => format!("{base}/room/{}", c.trim().to_uppercase()),
        None => format!("{base}/create"),
    }
}

enum Up {
    Open,
    Msg(Msg),
    Closed(String),
}

pub struct WsTransport {
    out: Sender<String>,
    inbox: Receiver<Up>,
    open: bool,
    closed: Option<String>,
}

impl WsTransport {
    /// Start connecting in the background. Messages sent before the socket opens wait for it.
    pub fn connect(url: String) -> Self {
        let (out, out_rx) = channel();
        let (up, inbox) = channel();
        std::thread::Builder::new().name("apex-net".into()).spawn(move || run(&url, out_rx, up)).expect("spawn network thread");
        WsTransport { out, inbox, open: false, closed: None }
    }
}

impl Transport for WsTransport {
    fn send(&mut self, msg: &Msg) {
        let _ = self.out.send(msg.encode());
    }

    fn poll(&mut self) -> Vec<Msg> {
        let mut v = Vec::new();
        loop {
            match self.inbox.try_recv() {
                Ok(Up::Open) => self.open = true,
                Ok(Up::Msg(m)) => v.push(m),
                Ok(Up::Closed(why)) => {
                    self.open = false;
                    self.closed.get_or_insert(why);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.open = false;
                    self.closed.get_or_insert_with(|| "Lost the connection.".into());
                    break;
                }
            }
        }
        v
    }

    fn connected(&self) -> bool {
        self.open
    }

    fn closed(&self) -> Option<String> {
        self.closed.clone()
    }
}

/// Dropping the transport (leaving the room) closes the channel, which ends the thread.
fn run(url: &str, out: Receiver<String>, up: Sender<Up>) {
    let mut ws = match open(url) {
        Ok(ws) => ws,
        Err(e) => {
            let _ = up.send(Up::Closed(e));
            return;
        }
    };
    let _ = up.send(Up::Open);
    let why = loop {
        // everything waiting to go out
        loop {
            match out.try_recv() {
                Ok(text) => {
                    if let Err(e) = ws.write(Message::text(text)) {
                        if !would_block(&e) {
                            break;
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _ = ws.close(None);
                    let _ = ws.flush();
                    return;
                }
            }
        }
        if let Err(e) = ws.flush() {
            if !would_block(&e) {
                break lost(&e);
            }
        }
        // then whatever has arrived; the short read timeout keeps this loop turning
        match ws.read() {
            Ok(Message::Text(t)) => {
                if let Some(m) = Msg::decode(&t) {
                    if up.send(Up::Msg(m)).is_err() {
                        return;
                    }
                }
            }
            Ok(Message::Close(frame)) => {
                break frame.map(|f| f.reason.to_string()).filter(|r| !r.is_empty()).unwrap_or_else(|| "The room closed the connection.".into());
            }
            Ok(_) => {}
            Err(e) if would_block(&e) => {}
            Err(e) => break lost(&e),
        }
    };
    let _ = up.send(Up::Closed(why));
}

fn would_block(e: &tungstenite::Error) -> bool {
    matches!(e, tungstenite::Error::Io(io) if matches!(io.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
}

fn lost(e: &tungstenite::Error) -> String {
    match e {
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => "The room closed the connection.".into(),
        e => format!("Lost the connection ({e})."),
    }
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn open(url: &str) -> Result<Socket, String> {
    let req = url.parse::<tungstenite::http::Uri>().map_err(|_| format!("The server address \"{url}\" is not a web address."))?;
    let host = req.host().ok_or_else(|| format!("The server address \"{url}\" has no host name."))?.to_string();
    let tls = req.scheme_str() == Some("wss");
    let port = req.port_u16().unwrap_or(if tls { 443 } else { 80 });
    let addrs: Vec<_> = (host.as_str(), port).to_socket_addrs().map_err(|_| format!("Could not find the server {host}. Are you online?"))?.collect();
    let mut stream = None;
    for a in &addrs {
        if let Ok(s) = TcpStream::connect_timeout(a, Duration::from_secs(6)) {
            stream = Some(s);
            break;
        }
    }
    let stream = stream.ok_or_else(|| format!("Could not reach the server {host}. Are you online?"))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(8)));
    #[allow(deprecated)] // ring has no post-quantum key exchange; fine for car positions
    let connector = tls.then(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        tungstenite::Connector::Rustls(Arc::new(cfg))
    });
    let (ws, _) = tungstenite::client_tls_with_config(url, stream, None, connector).map_err(|e| match e {
        tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r)) => match r.status().as_u16() {
            404 => format!("{host} is not a rooms server for this game (404). Check the server address."),
            s => format!("The server said no (HTTP {s})."),
        },
        e => format!("Could not connect to {host} ({e})."),
    })?;
    let sock = match ws.get_ref() {
        MaybeTlsStream::Plain(s) => s,
        MaybeTlsStream::Rustls(s) => &s.sock,
        _ => return Ok(ws),
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(4)));
    Ok(ws)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_urls() {
        assert_eq!(room_url("https://apex-rally-rooms.me.workers.dev/", None), "wss://apex-rally-rooms.me.workers.dev/create");
        assert_eq!(room_url("apex-rally-rooms.me.workers.dev", Some("k7qxm")), "wss://apex-rally-rooms.me.workers.dev/room/K7QXM");
        assert_eq!(room_url("http://localhost:8787", Some("AB2CD")), "ws://localhost:8787/room/AB2CD");
        assert_eq!(room_url("ws://localhost:8787", None), "ws://localhost:8787/create");
    }
}

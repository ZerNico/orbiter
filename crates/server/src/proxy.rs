//! An account's proxy (Route via proxy): SOCKS5 or HTTP, with an optional username
//! and password. Everything made for the account goes through it: the login, its website calls,
//! the captcha solver's and the game connection. Nothing falls back to a direct connection.
//!
//! HTTP calls hand it to reqwest ([`Proxy::reqwest`]); the game's TCP connection opens a tunnel
//! itself ([`Proxy::connect`]: a SOCKS5 `CONNECT`, or an HTTP `CONNECT`). The desktop's captcha
//! window can't give a proxy a password, so it goes through a [`relay`] on 127.0.0.1 that does.
//!
//! The password is never logged nor sent to the UI: [`Proxy`]'s `Debug` and `Display` leave it
//! out, and so do the errors.

use std::fmt;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::AbortOnDrop;
use crate::api::{ProxyKind, ProxyView};

/// A proxy and its credentials, as saved with the account.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Proxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    /// Empty: none (and no password).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub password: String,
}

impl fmt::Debug for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

/// `SOCKS5 1.2.3.4:1080`: never the credentials.
impl fmt::Display for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            ProxyKind::Socks5 => "SOCKS5",
            ProxyKind::Http => "HTTP",
        };
        write!(f, "{kind} proxy {}", join(&self.host, self.port))
    }
}

impl Proxy {
    /// Checked as typed in: a host, a port, a password only with a username; trimmed.
    pub fn new(
        kind: ProxyKind,
        host: &str,
        port: u16,
        username: &str,
        password: &str,
    ) -> Result<Self, String> {
        let host = host.trim().trim_start_matches('[').trim_end_matches(']');
        if host.is_empty() {
            return Err("Enter the proxy's address".into());
        }
        if host.contains(['/', '@', ' ', '?', '#']) {
            return Err("Enter the proxy's address as a host or IP, without a scheme".into());
        }
        if port == 0 {
            return Err("Enter the proxy's port".into());
        }
        let username = username.trim();
        if username.is_empty() && !password.is_empty() {
            return Err("Enter the proxy's username with its password".into());
        }
        if username.len() > 255 || password.len() > 255 {
            return Err("Keep the proxy's username and password to 255 characters".into());
        }
        Ok(Self {
            kind,
            host: host.to_owned(),
            port,
            username: username.to_owned(),
            password: password.to_owned(),
        })
    }

    /// `enabled`: Route via proxy is on.
    pub fn view(&self, enabled: bool) -> ProxyView {
        ProxyView {
            kind: self.kind,
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            has_password: !self.password.is_empty(),
            enabled,
        }
    }

    /// For reqwest: every request through it. SOCKS5 resolves the names at the proxy
    /// (`socks5h`), so DNS doesn't leak either.
    fn reqwest(&self) -> Result<reqwest::Proxy, reqwest::Error> {
        let scheme = match self.kind {
            ProxyKind::Socks5 => "socks5h",
            ProxyKind::Http => "http",
        };
        let proxy = reqwest::Proxy::all(format!("{scheme}://{}", join(&self.host, self.port)))?;
        Ok(if self.username.is_empty() {
            proxy
        } else {
            proxy.basic_auth(&self.username, &self.password)
        })
    }

    /// A TCP stream to `host:port` through the proxy.
    pub async fn connect(&self, host: &str, port: u16) -> io::Result<TcpStream> {
        let mut stream = (TcpStream::connect((self.host.as_str(), self.port)).await)
            .map_err(|e| self.error(format!("unreachable ({e})")))?;
        let tunnel = match self.kind {
            ProxyKind::Socks5 => self.socks5(&mut stream, host, port).await,
            ProxyKind::Http => self.http_connect(&mut stream, host, port).await,
        };
        tunnel.map_err(|e| match e.kind() {
            io::ErrorKind::Other => e,
            _ => self.error(format!("dropped the connection ({e})")),
        })?;
        Ok(stream)
    }

    fn error(&self, what: impl fmt::Display) -> io::Error {
        io::Error::other(format!("the {self} {what}"))
    }

    /// RFC 1928's `CONNECT`, with RFC 1929's username and password if there are any.
    async fn socks5<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        stream: &mut S,
        host: &str,
        port: u16,
    ) -> io::Result<()> {
        let auth = !self.username.is_empty();
        let greeting: &[u8] = if auth { &[5, 2, 0, 2] } else { &[5, 1, 0] };
        stream.write_all(greeting).await?;
        let mut chosen = [0u8; 2];
        stream.read_exact(&mut chosen).await?;
        if chosen[0] != 5 {
            return Err(self.error("isn't a SOCKS5 proxy"));
        }
        match chosen[1] {
            0 => {}
            2 if auth => {
                stream
                    .write_all(&socks5_login(&self.username, &self.password))
                    .await?;
                let mut answer = [0u8; 2];
                stream.read_exact(&mut answer).await?;
                if answer[1] != 0 {
                    return Err(self.error("rejected the username or password"));
                }
            }
            2 => return Err(self.error("wants a username and password")),
            _ => return Err(self.error("accepts none of our login methods")),
        }

        let mut request = vec![5, 1, 0];
        match host.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => {
                request.push(1);
                request.extend_from_slice(&ip.octets());
            }
            Ok(IpAddr::V6(ip)) => {
                request.push(4);
                request.extend_from_slice(&ip.octets());
            }
            Err(_) => {
                let name = u8::try_from(host.len())
                    .map_err(|_| io::Error::other(format!("host name too long: {host}")))?;
                request.extend_from_slice(&[3, name]);
                request.extend_from_slice(host.as_bytes());
            }
        }
        request.extend_from_slice(&port.to_be_bytes());
        stream.write_all(&request).await?;

        let mut reply = [0u8; 4];
        stream.read_exact(&mut reply).await?;
        if reply[1] != 0 {
            let why = match reply[1] {
                1 => "general failure",
                2 => "not allowed by its rules",
                3 => "network unreachable",
                4 => "host unreachable",
                5 => "connection refused",
                6 => "TTL expired",
                7 => "command not supported",
                8 => "address type not supported",
                _ => "unknown error",
            };
            return Err(self.error(format!("couldn't reach {}: {why}", join(host, port))));
        }
        // The address it bound, then its port: read and dropped.
        let left = match reply[3] {
            1 => 4,
            4 => 16,
            3 => usize::from(stream.read_u8().await?),
            _ => return Err(self.error("sent a malformed reply")),
        } + 2;
        let mut bound = vec![0u8; left];
        stream.read_exact(&mut bound).await?;
        Ok(())
    }

    /// An HTTP `CONNECT`, with Basic `Proxy-Authorization` if there's a username.
    async fn http_connect<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        stream: &mut S,
        host: &str,
        port: u16,
    ) -> io::Result<()> {
        let target = join(host, port);
        let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
        if !self.username.is_empty() {
            let credentials = format!("{}:{}", self.username, self.password);
            request += &format!(
                "Proxy-Authorization: Basic {}\r\n",
                base64(credentials.as_bytes())
            );
        }
        request += "\r\n";
        stream.write_all(request.as_bytes()).await?;
        let head = read_head(stream).await?;
        let status = (head.lines().next())
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok());
        match status {
            Some(200..=299) => Ok(()),
            Some(407) if self.username.is_empty() => {
                Err(self.error("wants a username and password"))
            }
            Some(407) => Err(self.error("rejected the username or password")),
            Some(code) => Err(self.error(format!("refused {target} (HTTP {code})"))),
            None => Err(self.error("isn't an HTTP proxy")),
        }
    }
}

/// A client builder whose every request goes through `proxy`, if there is one (never around
/// it).
pub fn client_builder(proxy: Option<&Proxy>) -> reqwest::Result<reqwest::ClientBuilder> {
    let builder = reqwest::Client::builder();
    Ok(match proxy {
        Some(proxy) => builder.proxy(proxy.reqwest()?),
        None => builder,
    })
}

/// The address the web sees `proxy` from: the first of these services to answer.
pub async fn exit_ip(proxy: &Proxy) -> Option<String> {
    const SERVICES: [&str; 3] = [
        "https://api.ipify.org",
        "https://checkip.amazonaws.com",
        "https://ifconfig.me/ip",
    ];
    let client = (client_builder(Some(proxy)).ok()?)
        .user_agent("curl/7.88")
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .ok()?;
    for url in SERVICES {
        let Ok(response) = client.get(url).send().await else {
            continue;
        };
        if let Ok(text) = response.text().await {
            let ip = text.trim();
            if ip.parse::<IpAddr>().is_ok() {
                return Some(ip.to_owned());
            }
        }
    }
    None
}

/// RFC 1929's username and password request.
pub(crate) fn socks5_login(user: &str, password: &str) -> Vec<u8> {
    let mut login = vec![1, user.len() as u8];
    login.extend_from_slice(user.as_bytes());
    login.push(password.len() as u8);
    login.extend_from_slice(password.as_bytes());
    login
}

/// A SOCKS5 reply with `code`, bound to 0.0.0.0:0.
pub(crate) fn socks5_reply(code: u8) -> [u8; 10] {
    [5, code, 0, 1, 0, 0, 0, 0, 0, 0]
}

fn refused(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why.to_owned())
}

/// A SOCKS5 server's side up to the request (RFC 1928, 1929): the client's greeting, its username
/// and password if `login` wants them, then its `CONNECT`; the host and port asked for, for the
/// caller to answer ([`socks5_reply`]). What's refused is answered first.
pub(crate) async fn socks5_accept(
    client: &mut TcpStream,
    login: Option<(&str, &str)>,
) -> io::Result<(String, u16)> {
    let mut head = [0u8; 2];
    client.read_exact(&mut head).await?;
    let mut methods = vec![0u8; usize::from(head[1])];
    client.read_exact(&mut methods).await?;
    let method = if login.is_some() { 2 } else { 0 };
    if head[0] != 5 || !methods.contains(&method) {
        client.write_all(&[5, 0xff]).await?;
        return Err(refused("not a SOCKS5 client with our login method"));
    }
    client.write_all(&[5, method]).await?;
    if let Some((user, password)) = login {
        let version = client.read_u8().await?;
        let mut u = vec![0u8; usize::from(client.read_u8().await?)];
        client.read_exact(&mut u).await?;
        let mut p = vec![0u8; usize::from(client.read_u8().await?)];
        client.read_exact(&mut p).await?;
        if version != 1 || u != user.as_bytes() || p != password.as_bytes() {
            client.write_all(&[1, 1]).await?;
            return Err(refused("wrong credentials"));
        }
        client.write_all(&[1, 0]).await?;
    }
    let mut request = [0u8; 4];
    client.read_exact(&mut request).await?;
    let host = match request[3] {
        1 => {
            let mut ip = [0u8; 4];
            client.read_exact(&mut ip).await?;
            std::net::Ipv4Addr::from(ip).to_string()
        }
        3 => {
            let mut name = vec![0u8; usize::from(client.read_u8().await?)];
            client.read_exact(&mut name).await?;
            String::from_utf8_lossy(&name).into_owned()
        }
        4 => {
            let mut ip = [0u8; 16];
            client.read_exact(&mut ip).await?;
            std::net::Ipv6Addr::from(ip).to_string()
        }
        _ => {
            client.write_all(&socks5_reply(8)).await?;
            return Err(refused("odd address type"));
        }
    };
    let port = client.read_u16().await?;
    if request[1] != 1 {
        client.write_all(&socks5_reply(7)).await?;
        return Err(refused("only CONNECT"));
    }
    Ok((host, port))
}

/// `host:port`, directly or through `proxy`.
pub async fn connect_to(proxy: Option<&Proxy>, host: &str, port: u16) -> io::Result<TcpStream> {
    match proxy {
        Some(proxy) => proxy.connect(host, port).await,
        None => TcpStream::connect((host, port)).await,
    }
}

/// `address` (`host:port`, an IPv6 host in brackets), as [`connect_to`].
pub async fn connect(proxy: Option<&Proxy>, address: &str) -> io::Result<TcpStream> {
    let (host, port) = address
        .rsplit_once(':')
        .and_then(|(h, p)| {
            Some((
                h.trim_start_matches('[').trim_end_matches(']'),
                p.parse().ok()?,
            ))
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("odd address {address:?}"),
            )
        })?;
    connect_to(proxy, host, port).await
}

/// `host:port`, an IPv6 address in brackets.
fn join(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// An HTTP head, up to the blank line, read a byte at a time so nothing after it is taken.
async fn read_head<S: AsyncRead + Unpin>(stream: &mut S) -> io::Result<String> {
    const MAX: usize = 16 * 1024;
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= MAX {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "HTTP head too long",
            ));
        }
        head.push(stream.read_u8().await?);
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A local HTTP proxy on 127.0.0.1 that tunnels each `CONNECT` through `proxy`, for a client
/// that can't give a proxy credentials (the captcha window). It stops when dropped.
pub struct Relay {
    /// `http://127.0.0.1:<port>`.
    pub url: String,
    _task: AbortOnDrop,
}

pub fn relay(proxy: Proxy) -> io::Result<Relay> {
    let (at, task) = serve_local("captcha relay", move |client| {
        let proxy = proxy.clone();
        async move { tunnel(client, &proxy).await }
    })?;
    Ok(Relay {
        url: format!("http://{at}"),
        _task: task,
    })
}

/// A listener on a free port of 127.0.0.1, each client served by `serve` in a task of its own
/// (a failure logged as `what`'s); it stops when the guard is dropped. Needs a Tokio runtime.
pub(crate) fn serve_local<F, S>(
    what: &'static str,
    serve: F,
) -> io::Result<(SocketAddr, AbortOnDrop)>
where
    F: Fn(TcpStream) -> S + Send + 'static,
    S: Future<Output = io::Result<()>> + Send + 'static,
{
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let listener = TcpListener::from_std(listener)?;
    let at = listener.local_addr()?;
    let task = tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let served = serve(client);
            tokio::spawn(async move {
                if let Err(e) = served.await {
                    tracing::debug!("{what}: {e}");
                }
            });
        }
    });
    Ok((at, AbortOnDrop::new(task.abort_handle())))
}

/// One client of the [`relay`]: its `CONNECT` opened through the proxy, then bytes both ways.
async fn tunnel(mut client: TcpStream, proxy: &Proxy) -> io::Result<()> {
    let head = read_head(&mut client).await?;
    let mut words = head.lines().next().unwrap_or("").split_whitespace();
    let target = match (words.next(), words.next()) {
        (Some("CONNECT"), Some(target)) => target.to_owned(),
        _ => {
            client
                .write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n")
                .await?;
            return Ok(());
        }
    };
    match connect(Some(proxy), &target).await {
        Ok(mut upstream) => {
            client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await?;
            tokio::io::copy_bidirectional(&mut client, &mut upstream).await?;
            Ok(())
        }
        Err(e) => {
            client
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                .await?;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxy(kind: ProxyKind, port: u16, user: &str, pass: &str) -> Proxy {
        Proxy::new(kind, "127.0.0.1", port, user, pass).unwrap()
    }

    #[test]
    fn checks_what_is_typed_in() {
        let p = Proxy::new(ProxyKind::Http, " [::1] ", 8080, " u ", "p").unwrap();
        assert_eq!((p.host.as_str(), p.username.as_str()), ("::1", "u"));
        assert!(Proxy::new(ProxyKind::Http, "", 1, "", "").is_err());
        assert!(Proxy::new(ProxyKind::Http, "http://x", 1, "", "").is_err());
        assert!(Proxy::new(ProxyKind::Http, "x", 0, "", "").is_err());
        assert!(Proxy::new(ProxyKind::Http, "x", 1, "", "secret").is_err());
    }

    #[test]
    fn never_shows_the_password() {
        let p = Proxy::new(ProxyKind::Socks5, "1.2.3.4", 1080, "user", "hunter2").unwrap();
        assert_eq!(p.to_string(), "SOCKS5 proxy 1.2.3.4:1080");
        assert!(!format!("{p:?}").contains("hunter2"));
        let view = serde_json::to_string(&p.view(true)).unwrap();
        assert!(!view.contains("hunter2") && view.contains("\"hasPassword\":true"));
    }

    #[test]
    fn makes_reqwest_proxies() {
        let socks = Proxy::new(ProxyKind::Socks5, "1.2.3.4", 1080, "u", "p").unwrap();
        // reqwest's Debug shows the credentials: never log one.
        assert!(format!("{:?}", socks.reqwest().unwrap()).contains(r#"scheme: "socks5h""#));
        let http = Proxy::new(ProxyKind::Http, "::1", 3128, "", "").unwrap();
        http.reqwest().unwrap();
    }

    #[test]
    fn encodes_base64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"user:pa ss"), "dXNlcjpwYSBzcw==");
    }

    /// A TCP echo server: what the tunnel reaches.
    async fn echo() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let (mut r, mut w) = s.split();
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                });
            }
        });
        port
    }

    /// A SOCKS5 server for one client, wanting `user`/`pass` if given, to 127.0.0.1 only.
    async fn socks5_server(auth: Option<(&'static str, &'static str)>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let Ok((host, port)) = socks5_accept(&mut s, auth).await else {
                return;
            };
            let target = if host == "localhost" {
                "127.0.0.1"
            } else {
                &host
            };
            match TcpStream::connect((target, port)).await {
                Ok(mut up) => {
                    s.write_all(&socks5_reply(0)).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut s, &mut up).await;
                }
                Err(_) => s.write_all(&socks5_reply(5)).await.unwrap(),
            }
        });
        port
    }

    /// An HTTP proxy for one client, wanting Basic `credentials` if given.
    async fn http_server(credentials: Option<&'static str>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let head = read_head(&mut s).await.unwrap();
            let target = head.split_whitespace().nth(1).unwrap().to_owned();
            if let Some(c) = credentials
                && !head.contains(&format!(
                    "Proxy-Authorization: Basic {}\r\n",
                    base64(c.as_bytes())
                ))
            {
                s.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
                    .await
                    .unwrap();
                return;
            }
            let mut up = TcpStream::connect(target).await.unwrap();
            s.write_all(b"HTTP/1.1 200 Connection Established\r\nVia: test\r\n\r\n")
                .await
                .unwrap();
            let _ = tokio::io::copy_bidirectional(&mut s, &mut up).await;
        });
        port
    }

    async fn round_trip(mut stream: TcpStream) {
        stream.write_all(b"ping").await.unwrap();
        let mut back = [0u8; 4];
        stream.read_exact(&mut back).await.unwrap();
        assert_eq!(&back, b"ping");
    }

    #[tokio::test]
    async fn tunnels_through_socks5() {
        let target = echo().await;
        let p = proxy(ProxyKind::Socks5, socks5_server(None).await, "", "");
        round_trip(
            connect(Some(&p), &format!("127.0.0.1:{target}"))
                .await
                .unwrap(),
        )
        .await;

        let p = proxy(
            ProxyKind::Socks5,
            socks5_server(Some(("u", "p"))).await,
            "u",
            "p",
        );
        round_trip(p.connect("localhost", target).await.unwrap()).await;

        let p = proxy(
            ProxyKind::Socks5,
            socks5_server(Some(("u", "p"))).await,
            "u",
            "bad",
        );
        let e = p
            .connect("127.0.0.1", target)
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("rejected the username or password"), "{e}");
        assert!(!e.contains("bad"));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed = listener.local_addr().unwrap().port();
        drop(listener);
        let p = proxy(ProxyKind::Socks5, socks5_server(None).await, "", "");
        let e = p
            .connect("127.0.0.1", closed)
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("connection refused"), "{e}");
    }

    #[tokio::test]
    async fn tunnels_through_http_connect() {
        let target = echo().await;
        let p = proxy(ProxyKind::Http, http_server(None).await, "", "");
        round_trip(
            connect(Some(&p), &format!("127.0.0.1:{target}"))
                .await
                .unwrap(),
        )
        .await;

        let p = proxy(ProxyKind::Http, http_server(Some("u:p")).await, "u", "p");
        round_trip(p.connect("127.0.0.1", target).await.unwrap()).await;

        let p = proxy(ProxyKind::Http, http_server(Some("u:p")).await, "", "");
        let e = p
            .connect("127.0.0.1", target)
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("wants a username and password"), "{e}");
    }

    #[tokio::test]
    async fn an_unreachable_proxy_says_so() {
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        let e = proxy(ProxyKind::Socks5, port, "", "")
            .connect("127.0.0.1", 1)
            .await
            .unwrap_err()
            .to_string();
        assert!(e.starts_with("the SOCKS5 proxy 127.0.0.1:"), "{e}");
        assert!(e.contains("unreachable"), "{e}");
    }

    #[tokio::test]
    async fn relays_connects_with_the_credentials() {
        let target = echo().await;
        let upstream = proxy(
            ProxyKind::Socks5,
            socks5_server(Some(("u", "p"))).await,
            "u",
            "p",
        );
        let relay = relay(upstream).unwrap();
        let local = Proxy::new(
            ProxyKind::Http,
            "127.0.0.1",
            relay.url.rsplit(':').next().unwrap().parse().unwrap(),
            "",
            "",
        )
        .unwrap();
        round_trip(local.connect("127.0.0.1", target).await.unwrap()).await;
    }
}

//! Local SOCKS5 router on 127.0.0.1:10808. WebView2 always points here. When VPN is off it
//! forwards directly; when VPN is on it chains through Leaf's SOCKS inbound on 127.0.0.1:11080.
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use std::sync::atomic::AtomicU8;

static VPN_MODE: AtomicBool = AtomicBool::new(false);
static STARTED: OnceLock<()> = OnceLock::new();
static LAN_STARTED: OnceLock<()> = OnceLock::new();
static LAN_ENABLED: AtomicU8 = AtomicU8::new(0);
pub const ROUTER_PORT: u16 = 10808;
pub const LAN_PORT: u16 = 10809;
pub const UPSTREAM_PORT: u16 = 11080;

pub fn set_vpn_mode(on: bool) {
    VPN_MODE.store(on, Ordering::Relaxed);
}

pub fn is_vpn_mode() -> bool {
    VPN_MODE.load(Ordering::Relaxed)
}

pub fn lan_enabled() -> bool {
    LAN_ENABLED.load(Ordering::Relaxed) != 0
}

/// Opt-in LAN sharing. The browser always keeps its private 127.0.0.1 listener; when enabled a
/// second listener on 0.0.0.0:10809 accepts requests (no authentication — only for trusted LANs).
pub fn set_lan_enabled(on: bool) -> bool {
    if !on {
        LAN_ENABLED.store(0, Ordering::Relaxed);
        return true;
    }
    ensure_started();
    if LAN_STARTED.get().is_none() {
        let Ok(listener) = std::net::TcpListener::bind(("0.0.0.0", LAN_PORT)) else {
            return false;
        };
        if LAN_STARTED.set(()).is_ok() {
            let _ = std::thread::Builder::new().name("rusta-socks-lan".into()).spawn(move || {
                for stream in listener.incoming().flatten() {
                    if LAN_ENABLED.load(Ordering::Relaxed) == 0 {
                        drop(stream);
                        continue;
                    }
                    let _ = std::thread::Builder::new().name("rusta-socks-lan-conn".into()).spawn(move || {
                        let _ = handle_client(stream);
                    });
                }
            });
        }
    }
    LAN_ENABLED.store(1, Ordering::Relaxed);
    true
}

pub fn ensure_started() {
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new().name("rusta-socks-router".into()).spawn(|| {
            let addr = format!("127.0.0.1:{ROUTER_PORT}");
            let listener = match std::net::TcpListener::bind(&addr) {
                Ok(l) => l,
                Err(_) => return,
            };
            for stream in listener.incoming().flatten() {
                let _ = std::thread::Builder::new().name("rusta-socks-conn".into()).spawn(move || {
                    let _ = handle_client(stream);
                });
            }
        });
    });
}

fn read_exact(s: &mut TcpStream, buf: &mut [u8]) -> std::io::Result<()> {
    s.read_exact(buf)
}

fn read_addr(s: &mut TcpStream) -> std::io::Result<(Vec<u8>, String, u16)> {
    let mut atyp = [0u8; 1];
    read_exact(s, &mut atyp)?;
    let mut raw = vec![atyp[0]];
    let host = match atyp[0] {
        1 => {
            let mut ip = [0u8; 4];
            read_exact(s, &mut ip)?;
            raw.extend_from_slice(&ip);
            std::net::Ipv4Addr::from(ip).to_string()
        }
        3 => {
            let mut len = [0u8; 1];
            read_exact(s, &mut len)?;
            let mut dom = vec![0u8; len[0] as usize];
            read_exact(s, &mut dom)?;
            raw.push(len[0]);
            raw.extend_from_slice(&dom);
            String::from_utf8_lossy(&dom).to_string()
        }
        4 => {
            let mut ip = [0u8; 16];
            read_exact(s, &mut ip)?;
            raw.extend_from_slice(&ip);
            std::net::Ipv6Addr::from(ip).to_string()
        }
        _ => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "bad atyp")),
    };
    let mut pb = [0u8; 2];
    read_exact(s, &mut pb)?;
    raw.extend_from_slice(&pb);
    Ok((raw, host, u16::from_be_bytes(pb)))
}

fn connect_timeout(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let timeout = Duration::from_secs(8);
    let addrs: Vec<SocketAddr> = (host, port).to_socket_addrs()?.collect();
    let mut last = None;
    for a in addrs {
        match TcpStream::connect_timeout(&a, timeout) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no address")))
}

fn reply(s: &mut TcpStream, code: u8) -> std::io::Result<()> {
    s.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0])
}

fn relay(mut a: TcpStream, mut b: TcpStream) {
    let _ = a.set_read_timeout(Some(Duration::from_secs(300)));
    let _ = b.set_read_timeout(Some(Duration::from_secs(300)));
    let Ok(mut a2) = a.try_clone() else { return };
    let Ok(mut b2) = b.try_clone() else { return };
    let t1 = std::thread::spawn(move || {
        let _ = std::io::copy(&mut a, &mut b);
        let _ = b.shutdown(std::net::Shutdown::Write);
    });
    let _ = std::io::copy(&mut b2, &mut a2);
    let _ = a2.shutdown(std::net::Shutdown::Write);
    let _ = t1.join();
}

fn handle_client(mut s: TcpStream) -> std::io::Result<()> {
    let _ = s.set_read_timeout(Some(Duration::from_secs(15)));
    let mut head = [0u8; 2];
    read_exact(&mut s, &mut head)?;
    if head[0] != 5 {
        return Ok(());
    }
    let mut methods = vec![0u8; head[1] as usize];
    read_exact(&mut s, &mut methods)?;
    s.write_all(&[5, 0])?;
    let mut req = [0u8; 3];
    read_exact(&mut s, &mut req)?;
    if req[0] != 5 || req[1] != 1 {
        let _ = reply(&mut s, 7);
        return Ok(());
    }
    let (raw, host, port) = read_addr(&mut s)?;
    let upstream = VPN_MODE.load(Ordering::Relaxed);
    let remote = if upstream {
        let mut up = match TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], UPSTREAM_PORT)),
            Duration::from_millis(2500),
        ) {
            Ok(u) => u,
            Err(_) => {
                let _ = reply(&mut s, 1);
                return Ok(());
            }
        };
        let _ = up.set_read_timeout(Some(Duration::from_secs(12)));
        let _ = up.set_write_timeout(Some(Duration::from_secs(12)));
        up.write_all(&[5, 1, 0])?;
        let mut hello = [0u8; 2];
        up.read_exact(&mut hello)?;
        up.write_all(&[5, 1, 0])?;
        up.write_all(&raw)?;
        let mut rh = [0u8; 3];
        up.read_exact(&mut rh)?;
        if rh[1] != 0 {
            let _ = reply(&mut s, 4);
            return Ok(());
        }
        let mut r = [0u8; 1];
        up.read_exact(&mut r)?;
        match r[0] {
            1 => { let mut b = [0u8; 6]; up.read_exact(&mut b)?; }
            3 => { let mut l = [0u8; 1]; up.read_exact(&mut l)?; let mut b = vec![0u8; l[0] as usize + 2]; up.read_exact(&mut b)?; }
            4 => { let mut b = [0u8; 18]; up.read_exact(&mut b)?; }
            _ => {}
        }
        up
    } else {
        match connect_timeout(&host, port) {
            Ok(remote) => remote,
            Err(_) => {
                let _ = reply(&mut s, 5);
                return Ok(());
            }
        }
    };
    s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])?;
    let _ = s.set_read_timeout(None);
    let _ = remote.set_read_timeout(None);
    relay(s, remote);
    Ok(())
}

use base64::Engine as _;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{mpsc::Sender, Arc, Mutex};
use std::time::{Duration, Instant};

const LEAF_EXE: &[u8] = include_bytes!("../tools/vpn/leaf/leaf-x86_64-pc-windows-gnu.exe");
const WINTUN_DLL: &[u8] = include_bytes!("../tools/vpn/wintun/wintun/bin/amd64/wintun.dll");
const DBIP_GZ: &[u8] = include_bytes!("../tools/vpn/dbip.csv.gz");

pub const DEFAULT_CHANNELS: &[&str] = &[
    "DirectVPN",
    "v2ray_hub1",
    "Iran_Config",
    "FoxNim",
    "azadi_az_inja_migzare",
    "Outline_Vpn",
    "v2rayNG_Matsuri",
    "V2RayTz",
    "IRN_VPN",
    "free_v2rayyy",
    "V2rayNGn",
    "v2rayng_org",
    "proxy_mtm",
    "forwardv2ray",
    "meli_proxyy",
    "ConfigsHUB",
    "v2raybaz",
    "EliV2ray",
    "ZibaNabz",
    "V2rayNG3",
    "ExpressVPNip",
    "V2RAYNG_VPNT",
    "iran_v2ray1",
    "config_v2ray",
    "v2ray_config",
    "configs_v2ray",
    "MT_TEAM_IRAN",
    "Configsnet",
    "MARAMBASHI",
    "V2pedia",
    "v2ray_free_conf",
    "IP_CF_Config",
    "Evay_vpn",
    "BigSmoke_Config",
    "v2rayng_config_for_iran",
    "IR3erver",
    "v2ray_aq",
    "ServerNett",
    "ConfigX2ray",
    "v2rayngvpn",
    "customv2ray",
    "V2range",
    "v2ray6388",
    "vpn_Nv1",
    "SimChin_ir",
    "V2rayngSeven",
    "NeTnewz",
    "v2ray_cartel",
    "VpnMizban",
    "V2rayEnglish",
    "mahsa_net",
    "proxymtprotoir",
    "hamedvpns",
    "acccrd",
    "Hddfiy",
    "SudoFlux",
    "crayingroom",
    "MORFINET",
    "sexyboyvpn",
    "xixv2ray",
    "oliver_soul",
    "DrovOne",
    "saministamm",
    "vasl_bashim",
    "TunnelNim",
    "ProxyMmDFreak",
    "KurdConfing",
    "Gangstersdonotcry",
    "xAmyraly",
    "Loopline_ir",
    "familyconfigs",
    "blackRay",
    "moft_VPN",
    "Begoo_VPN",
    "Cornerfoot",
    "Kanfing_kade",
    "amir_alternative_official",
    "VPNCUSTOMIZE",
    "Masir_Sefid",
];

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct VpnServer {
    pub key: String,
    pub uri: String,
    pub protocol: String,
    pub host: String,
    pub port: u16,
    pub remark: String,
    pub flag: String,
    pub proxy_line: String,
    #[serde(default)]
    pub tcp_ms: u32,
    #[serde(default)]
    pub real_ms: u32,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub score: i32,
    #[serde(default)]
    pub success: u32,
    #[serde(default)]
    pub fail: u32,
    #[serde(default)]
    pub fail_streak: u32,
}

#[derive(Serialize, Deserialize, Default)]
struct StoredVpn {
    servers: Vec<VpnServer>,
}

pub fn vpn_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("RustaBrowser").join("vpn")
}

fn channels_file() -> PathBuf {
    vpn_dir().join("channels.txt")
}

fn servers_file() -> PathBuf {
    vpn_dir().join("servers.json")
}

fn extract_runtime() -> Result<(PathBuf, PathBuf), String> {
    let dir = vpn_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create VPN folder: {e}"))?;
    let leaf = dir.join("leaf.exe");
    let wintun = dir.join("wintun.dll");
    if !leaf.exists() || fs::metadata(&leaf).map(|m| m.len()).unwrap_or(0) != LEAF_EXE.len() as u64 {
        fs::write(&leaf, LEAF_EXE).map_err(|e| format!("Cannot unpack VPN core: {e}"))?;
    }
    if !wintun.exists() {
        let _ = fs::write(&wintun, WINTUN_DLL);
    }
    Ok((leaf, wintun))
}

pub fn real_ping(servers: Vec<VpnServer>, tx: Sender<VpnEvent>) -> Vec<VpnServer> {
    xray_real_ping(servers, tx)
}

pub fn load_servers() -> Vec<VpnServer> {
    let mut servers = fs::read(servers_file())
        .ok()
        .and_then(|b| serde_json::from_slice::<StoredVpn>(&b).ok())
        .map(|s| s.servers)
        .unwrap_or_default();
    // Keep previously saved configs: they are the bootstrap path when Telegram is blocked.
    servers.retain(|s| !s.proxy_line.is_empty() && !s.host.is_empty());
    servers
}

pub fn save_servers(servers: &[VpnServer]) {
    let dir = vpn_dir();
    let _ = fs::create_dir_all(&dir);
    if let Ok(bytes) = serde_json::to_vec_pretty(&StoredVpn { servers: servers.to_vec() }) {
        let _ = fs::write(dir.join("servers.json.tmp"), &bytes);
        let _ = fs::rename(dir.join("servers.json.tmp"), servers_file());
    }
}

pub fn load_channels() -> Vec<String> {
    let path = channels_file();
    let mut chans = if path.exists() {
        parse_channels(&fs::read_to_string(&path).unwrap_or_default())
    } else {
        Vec::new()
    };
    // Add any newly shipped default channels, while preserving user edits. A marker avoids
    // re-adding a default that the user deliberately removed.
    let marker = vpn_dir().join(".channels_v2");
    if !marker.exists() {
        for d in DEFAULT_CHANNELS {
            if !chans.iter().any(|c| c.eq_ignore_ascii_case(d)) {
                chans.push((*d).to_string());
            }
        }
        let mut content = String::from("# Public Telegram channels only — no Telegram login is used.\n# One @channel per line. Lines starting with # are ignored.\n");
        for c in &chans { content.push('@'); content.push_str(c); content.push('\n'); }
        let _ = fs::create_dir_all(vpn_dir());
        let _ = fs::write(&path, content);
        let _ = fs::write(&marker, b"2");
    }
    chans
}

fn parse_channels(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let raw = line.trim_start_matches('@').trim_end_matches('/');
        let name = if let Some(rest) = raw.strip_prefix("https://t.me/") {
            rest.split('?').next().unwrap_or("").trim_start_matches('@').trim_end_matches('/')
        } else if let Some(rest) = raw.strip_prefix("t.me/") {
            rest.split('?').next().unwrap_or("").trim_end_matches('/')
        } else {
            raw
        };
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(name)) {
            out.push(name.to_string());
        }
    }
    out
}

pub fn ensure_channels_file() -> PathBuf {
    let _ = load_channels();
    channels_file()
}

impl VpnServer {
    /// Latency shown and scored: real end-to-end proxy test when available, otherwise TCP RTT.
    pub fn ping(&self) -> u32 {
        if self.real_ms > 0 { self.real_ms } else { self.tcp_ms }
    }
}

pub fn score_of(latency_ms: u32, success: u32, fail: u32) -> i32 {
    let base = 100 - (latency_ms.min(1200) as i32 / 16).min(60);
    (base + success.min(20) as i32 * 3 - fail.min(10) as i32 * 10).clamp(0, 150)
}

fn flag_from_remark(remark: &str) -> String {
    let chars: Vec<char> = remark.chars().collect();
    for w in chars.windows(2) {
        if (0x1F1E6..=0x1F1FF).contains(&(w[0] as u32)) && (0x1F1E6..=0x1F1FF).contains(&(w[1] as u32)) {
            return format!("{}{}", w[0], w[1]);
        }
    }
    let lower = remark.to_lowercase();
    let map: &[(&str, &str)] = &[
        ("germany", "🇩🇪"), ("آلمان", "🇩🇪"), ("deutsch", "🇩🇪"), ("#de", "🇩🇪"), (" de ", "🇩🇪"),
        ("netherland", "🇳🇱"), ("هلند", "🇳🇱"), ("holland", "🇳🇱"), ("#nl", "🇳🇱"),
        ("france", "🇫🇷"), ("فرانسه", "🇫🇷"), ("#fr", "🇫🇷"),
        ("united states", "🇺🇸"), ("america", "🇺🇸"), ("آمریکا", "🇺🇸"), ("#us", "🇺🇸"),
        ("united kingdom", "🇬🇧"), ("england", "🇬🇧"), ("london", "🇬🇧"), ("انگلیس", "🇬🇧"), ("#gb", "🇬🇧"),
        ("turkey", "🇹🇷"), ("turkiye", "🇹🇷"), ("ترکیه", "🇹🇷"), ("#tr", "🇹🇷"),
        ("russia", "🇷🇺"), ("روسیه", "🇷🇺"), ("#ru", "🇷🇺"),
        ("iran", "🇮🇷"), ("ایران", "🇮🇷"), ("#ir", "🇮🇷"),
        ("sweden", "🇸🇪"), ("finland", "🇫🇮"), ("poland", "🇵🇱"), ("singapore", "🇸🇬"), ("japan", "🇯🇵"),
        ("canada", "🇨🇦"), ("romania", "🇷🇴"), ("austria", "🇦🇹"), ("switzerland", "🇨🇭"), ("spain", "🇪🇸"),
        ("italy", "🇮🇹"), ("india", "🇮🇳"), ("china", "🇨🇳"), ("hong kong", "🇭🇰"), ("korea", "🇰🇷"),
        ("australia", "🇦🇺"), ("brazil", "🇧🇷"), ("ukraine", "🇺🇦"), ("czech", "🇨🇿"), ("latvia", "🇱🇻"),
        ("lithuania", "🇱🇹"), ("estonia", "🇪🇪"), ("moldova", "🇲🇩"), ("bulgaria", "🇧🇬"), ("hungary", "🇭🇺"),
        ("norway", "🇳🇴"), ("denmark", "🇩🇰"), ("belgium", "🇧🇪"), ("ireland", "🇮🇪"), ("portugal", "🇵🇹"),
        ("greece", "🇬🇷"), ("israel", "🇮🇱"), ("georgia", "🇬🇪"), ("armenia", "🇦🇲"), ("azerbaijan", "🇦🇿"),
        ("kazakhstan", "🇰🇿"), ("emirates", "🇦🇪"), ("dubai", "🇦🇪"), ("uae", "🇦🇪"),
    ];
    for (k, v) in map {
        if lower.contains(k) {
            return (*v).to_string();
        }
    }
    "🌐".into()
}

fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "'").replace('\r', "").replace('\n', ""))
}

fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned()
}

fn query_map(url: &url::Url) -> HashMap<String, String> {
    url.query_pairs().map(|(k, v)| (k.to_lowercase(), v.into_owned())).collect()
}

fn first_opt(m: &HashMap<String, String>, keys: &[&str]) -> String {
    for k in keys {
        if let Some(v) = m.get(*k) {
            if !v.is_empty() {
                return v.clone();
            }
        }
    }
    String::new()
}

fn parse_uri(uri: &str) -> Option<VpnServer> {
    let uri = uri.trim().trim_end_matches(|c: char| c == ')' || c == '(' || c == ',' || c == ';');
    let remark_raw = uri.split_once('#').map(|x| decode(x.1)).unwrap_or_default();
    let flag = flag_from_remark(&remark_raw);
    let remark: String = remark_raw.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(60).collect();
    if uri.starts_with("vless://") {
        let u = url::Url::parse(uri).ok()?;
        let host = u.host_str()?.to_string();
        let port = u.port()?;
        let uuid = decode(u.username());
        if uuid.is_empty() {
            return None;
        }
        let m = query_map(&u);
        let typ = first_opt(&m, &["type", "net"]);
        if !matches!(typ.as_str(), "" | "tcp" | "raw" | "ws") {
            return None; // Leaf does not support gRPC/XHTTP transport
        }
        let security = first_opt(&m, &["security"]);
        let reality = security == "reality";
        let tls = security == "tls" || security == "reality";
        let ws = typ == "ws";
        if reality && ws {
            return None;
        }
        let mut p = format!("vless, {}, {}, {}", q(&host), port, q(&uuid));
        if tls {
            p.push_str(", tls=true");
        }
        if let Some(sni) = Some(first_opt(&m, &["sni", "peer"])).filter(|s| !s.is_empty()) {
            p.push_str(&format!(", sni={}", q(&sni)));
        } else if tls {
            p.push_str(&format!(", sni={}", q(&host)));
        }
        if ws {
            let path = first_opt(&m, &["path"]);
            let whost = first_opt(&m, &["host"]);
            p.push_str(", ws=true");
            p.push_str(&format!(", ws-path={}", q(if path.is_empty() { "/" } else { &path })));
            if !whost.is_empty() {
                p.push_str(&format!(", ws-host={}", q(&whost)));
            }
        }
        if reality {
            let pbk = first_opt(&m, &["pbk", "publickey"]);
            let sid = first_opt(&m, &["sid", "shortid"]);
            if pbk.is_empty() {
                return None;
            }
            p.push_str(&format!(", reality=true, reality-public-key={}, reality-short-id={}", q(&pbk), q(&sid)));
        }
        let insecure = matches!(first_opt(&m, &["allowinsecure", "insecure"]).as_str(), "1" | "true");
        if insecure {
            p.push_str(", tls-insecure=true");
        }
        let key = format!("vless|{host}|{port}|{uuid}|{typ}|{security}|{}", first_opt(&m, &["pbk", "path"]));
        Some(VpnServer { key, uri: uri.to_string(), protocol: "VLESS".into(), host, port, remark: if remark.is_empty() { "VLESS".into() } else { remark }, flag, proxy_line: p, tcp_ms: 0, real_ms: 0, ip: String::new(), score: 0, success: 0, fail: 0, fail_streak: 0 })
    } else if uri.starts_with("trojan://") {
        let u = url::Url::parse(uri).ok()?;
        let host = u.host_str()?.to_string();
        let port = u.port()?;
        let pw = decode(u.username());
        if pw.is_empty() {
            return None;
        }
        let m = query_map(&u);
        let typ = first_opt(&m, &["type", "net"]);
        if !matches!(typ.as_str(), "" | "tcp" | "raw" | "ws") {
            return None;
        }
        let ws = typ == "ws";
        let mut p = format!("trojan, {}, {}, {}", q(&host), port, q(&pw));
        p.push_str(", tls=true");
        let sni = first_opt(&m, &["sni", "peer"]);
        p.push_str(&format!(", sni={}", q(if sni.is_empty() { &host } else { &sni })));
        if ws {
            let path = first_opt(&m, &["path"]);
            let whost = first_opt(&m, &["host"]);
            p.push_str(", ws=true");
            p.push_str(&format!(", ws-path={}", q(if path.is_empty() { "/" } else { &path })));
            if !whost.is_empty() {
                p.push_str(&format!(", ws-host={}", q(&whost)));
            }
        }
        if matches!(first_opt(&m, &["allowinsecure", "insecure"]).as_str(), "1" | "true") {
            p.push_str(", tls-insecure=true");
        }
        let key = format!("trojan|{host}|{port}|{pw}|{typ}|{}", first_opt(&m, &["path"]));
        Some(VpnServer { key, uri: uri.to_string(), protocol: "Trojan".into(), host, port, remark: if remark.is_empty() { "Trojan".into() } else { remark }, flag, proxy_line: p, tcp_ms: 0, real_ms: 0, ip: String::new(), score: 0, success: 0, fail: 0, fail_streak: 0 })
    } else if uri.starts_with("ss://") {
        let body = uri.trim_start_matches("ss://").split('#').next().unwrap_or("");
        let (main, query) = body.split_once('?').unwrap_or((body, ""));
        if query.to_lowercase().contains("plugin=") {
            return None; // SIP003 plugins are separate binaries; skip safely
        }
        let (userinfo, hostport) = if let Some((u, h)) = main.rsplit_once('@') {
            let decoded = if u.contains(':') { decode(u) } else {
                let raw = u.trim_end_matches('=');
                base64::engine::general_purpose::STANDARD
                    .decode(raw)
                    .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(raw))
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_else(|_| decode(u))
            };
            (decoded, decode(h))
        } else {
            let raw = main.trim_end_matches('=');
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(raw)
                .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(raw))
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .ok()?;
            let (u, h) = decoded.rsplit_once('@')?;
            (u.to_string(), h.to_string())
        };
        let (method, password) = userinfo.split_once(':')?;
        if method.is_empty() || password.is_empty() {
            return None;
        }
        let hp = hostport.trim_end_matches('/');
        let (host, port_s) = if hp.starts_with('[') {
            let (h, rest) = hp[1..].split_once(']')?;
            (h.to_string(), rest.strip_prefix(':')?)
        } else {
            let (h, p) = hp.rsplit_once(':')?;
            (h.to_string(), p)
        };
        let port: u16 = port_s.parse().ok()?;
        let p = format!("shadowsocks, {}, {}, {}, {}", q(&host), port, q(method), q(password));
        let key = format!("ss|{host}|{port}|{method}|{password}");
        Some(VpnServer { key, uri: uri.to_string(), protocol: "Shadowsocks".into(), host, port, remark: if remark.is_empty() { "Shadowsocks".into() } else { remark }, flag, proxy_line: p, tcp_ms: 0, real_ms: 0, ip: String::new(), score: 0, success: 0, fail: 0, fail_streak: 0 })
    } else {
        None
    }
}

fn extract_uris(html: &str) -> Vec<String> {
    // Telegram wraps URLs with HTML entities and markup; convert to plain text-ish first.
    let text = html.replace("&amp;", "&").replace("&#33;", "!").replace("&#61;", "=").replace("<br>", "\n").replace("<br/>", "\n");
    let re = Regex::new(r#"(?:vless|vmess|trojan|ss|hysteria2|hy2|tuic)://[^\s<>"']+"#).unwrap();
    let mut out: Vec<String> = Vec::new();
    for m in re.find_iter(&text) {
        let mut u = m.as_str().trim().trim_end_matches(|c: char| c == ')' || c == '(' || c == ',' || c == ';' || c == ']' || c == '[').to_string();
        if u.contains("&lt;") || u.contains("&gt;") {
            u = u.split('&').next().unwrap_or("").to_string();
        }
        if u.len() > 12 && u.len() < 12000 {
            out.push(u);
        }
    }
    out
}

pub enum VpnEvent {
    Progress(String),
    Done { servers: Vec<VpnServer>, stats: String },
    Error(String),
}

/// Offline IPv4 → ISO country lookup using the bundled DB-IP Lite database (CC BY 4.0).
fn load_geo() -> Vec<(u32, u32, [u8; 2])> {
    use std::io::Read;
    let mut decoder = flate2::read::GzDecoder::new(DBIP_GZ);
    let mut text = String::new();
    if decoder.read_to_string(&mut text).is_err() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(600_000);
    for line in text.lines() {
        let mut it = line.split(',');
        let (Some(a), Some(b), Some(cc)) = (it.next(), it.next(), it.next()) else { continue };
        if a.contains(':') || cc.len() != 2 {
            continue;
        }
        let (Ok(ip1), Ok(ip2)) = (a.parse::<std::net::Ipv4Addr>(), b.parse::<std::net::Ipv4Addr>()) else { continue };
        let c = cc.as_bytes();
        if !c[0].is_ascii_uppercase() || !c[1].is_ascii_uppercase() {
            continue;
        }
        out.push((u32::from(ip1), u32::from(ip2), [c[0], c[1]]));
    }
    out
}

fn geo_flag(db: &[(u32, u32, [u8; 2])], ip: &str) -> String {
    let Ok(addr) = ip.parse::<std::net::Ipv4Addr>() else { return String::new() };
    let n = u32::from(addr);
    let idx = db.partition_point(|r| r.1 < n);
    match db.get(idx) {
        Some((start, end, cc)) if n >= *start && n <= *end => String::from_utf8_lossy(cc).to_string(),
        _ => String::new(),
    }
}

fn tcp_ping(servers: &mut Vec<VpnServer>) {
    let queue: Mutex<VecDeque<usize>> = Mutex::new((0..servers.len()).collect());
    let results: Mutex<Vec<(usize, u32, String)>> = Mutex::new(Vec::new());
    let hosts: Vec<(String, u16)> = servers.iter().map(|s| (s.host.clone(), s.port)).collect();
    let workers = 64.min(servers.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let queue = &queue;
            let results = &results;
            let hosts = &hosts;
            scope.spawn(move || loop {
                let idx = { queue.lock().unwrap().pop_front() };
                let Some(i) = idx else { break };
                let (host, port) = &hosts[i];
                let start = Instant::now();
                let mut ip = String::new();
                let ok = std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), *port))
                    .ok()
                    .and_then(|mut addrs| addrs.next())
                    .and_then(|a| {
                        ip = a.ip().to_string();
                        std::net::TcpStream::connect_timeout(&a, Duration::from_millis(900)).ok()
                    })
                    .is_some();
                if ok {
                    results.lock().unwrap().push((i, start.elapsed().as_millis().max(1) as u32, ip));
                }
            });
        }
    });
    let mut rows = results.into_inner().unwrap_or_default();
    rows.sort_by_key(|r| r.1);
    let db = load_geo();
    let mut out = Vec::with_capacity(rows.len());
    for (i, ms, ip) in rows {
        let mut s = servers[i].clone();
        s.tcp_ms = ms;
        let cc = geo_flag(&db, &ip);
        if !cc.is_empty() {
            s.flag = cc;
        }
        s.ip = ip;
        out.push(s);
    }
    *servers = out;
}

fn leaf_output(leaf: &std::path::Path, args: &[&str]) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(leaf);
    cmd.args(args).stdin(Stdio::null());
    cmd.creation_flags(0x0800_0000);
    cmd.output()
}

/// End-to-end latency test through each proxy using Leaf's own `-t` outbound probe. This catches
/// configs whose server port is open but whose credentials/TLS/transport are broken.
fn leaf_real_ping_legacy(servers: Vec<VpnServer>, tx: Sender<VpnEvent>) -> Vec<VpnServer> {
    if servers.is_empty() {
        return servers;
    }
    let (leaf, _wintun) = match extract_runtime() {
        Ok(v) => v,
        Err(_) => return servers,
    };
    let dir = vpn_dir();
    let mut cfg = String::from("[General]\nloglevel = error\n\n[Proxy]\n");
    for (i, s) in servers.iter().enumerate() {
        cfg.push_str(&format!("s{i} = {}\n", s.proxy_line));
    }
    cfg.push_str("\n[Rule]\nFINAL, s0\n");
    let cfg_path = dir.join("test.conf");
    if fs::write(&cfg_path, &cfg).is_err() {
        return servers;
    }
    // Skip real probing if Leaf rejects the generated config (e.g. a protocol nuance).
    if let Ok(out) = leaf_output(&leaf, &["-T", "-c", &cfg_path.to_string_lossy()]) {
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        if !out.status.success() && !text.contains("ok") {
            return servers;
        }
    } else {
        return servers;
    }
    let total = servers.len();
    let queue: Mutex<VecDeque<usize>> = Mutex::new((0..total).collect());
    let results: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
    let progress = Mutex::new(0usize);
    let tx_ref = &tx;
    std::thread::scope(|scope| {
        for _ in 0..10.min(total) {
            let queue = &queue;
            let results = &results;
            let progress = &progress;
            let leaf = &leaf;
            let cfg_path = &cfg_path;
            scope.spawn(move || loop {
                let idx = { queue.lock().unwrap().pop_front() };
                let Some(i) = idx else { break };
                let tag = format!("s{i}");
                let ms = if let Ok(out) = leaf_output(leaf, &["-c", &cfg_path.to_string_lossy(), "-t", &tag, "-d", "2"]) {
                    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
                    if out.status.success() && !text.contains("TCP failed") {
                        text.lines().find_map(|l| {
                            let first = l.trim().trim_start_matches("TCP ok in").trim_end_matches("ms").trim();
                            if l.contains("TCP ok") { first.parse::<u32>().ok().map(|v| v.max(1)) } else { None }
                        }).unwrap_or(0)
                    } else {
                        0
                    }
                } else {
                    0
                };
                if ms > 0 {
                    results.lock().unwrap().push((i, ms));
                }
                let mut n = progress.lock().unwrap();
                *n += 1;
                let _ = tx_ref.send(VpnEvent::Progress(format!("Real ping via VPN core {}/{}…", *n, total)));
            });
        }
    });
    let mut rows = results.into_inner().unwrap_or_default();
    let mut out: Vec<VpnServer> = rows
        .drain(..)
        .filter_map(|(i, ms)| {
            let mut s = servers[i].clone();
            s.real_ms = ms;
            Some(s)
        })
        .collect();
    out.sort_by_key(|s| s.ping());
    out
}

/// Fetch public channel previews, parse configs, dedupe, TCP-test in parallel and return live
/// servers sorted by latency. Runs entirely on a worker thread.
pub fn spawn_fetch(channels: Vec<String>, known: Vec<VpnServer>, tx: Sender<VpnEvent>) {
    let _ = std::thread::Builder::new().name("rusta-vpn-fetch".into()).spawn(move || {
        let _ = tx.send(VpnEvent::Progress("Fetching public Telegram channels…".into()));
        if channels.is_empty() {
            let _ = tx.send(VpnEvent::Error("No public channels configured. Add a channel in Telegram channels.".into()));
            return;
        }
        let uris: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let failed: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let queue = Mutex::new(channels.iter().cloned().collect::<VecDeque<_>>());
        let done = AtomicU16::new(0);
        let total = channels.len() as u16;
        std::thread::scope(|scope| {
            for _ in 0..4.min(channels.len()) {
                let queue = &queue;
                let uris = &uris;
                let failed = &failed;
                let tx = tx.clone();
                let done = &done;
                scope.spawn(move || loop {
                    let ch = { queue.lock().unwrap().pop_front() };
                    let Some(ch) = ch else { break };
                    let url = format!("https://t.me/s/{ch}");
                    let headers = "User-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36\r\nAccept-Language: en-US,en;q=0.9\r\n";
                    let got = crate::download::http_get(&url, headers, 12_000, 8 * 1024 * 1024);
                    match got {
                        Ok((200, _, body)) => {
                            let html = String::from_utf8_lossy(&body);
                            let found = extract_uris(&html);
                            if found.is_empty() {
                                failed.lock().unwrap().push(format!("@{ch}: no configs found"));
                            }
                            uris.lock().unwrap().extend(found);
                        }
                        Ok((code, _, _)) => failed.lock().unwrap().push(format!("@{ch}: HTTP {code}")),
                        Err(e) => failed.lock().unwrap().push(format!("@{ch}: {e}")),
                    }
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    let _ = tx.send(VpnEvent::Progress(format!("Fetching channels {n}/{total}…")));
                });
            }
        });
        let all = uris.into_inner().unwrap_or_default();
        if all.is_empty() {
            let f = failed.into_inner().unwrap_or_default();
            let msg = if f.is_empty() {
                "No configs were found. Telegram may be blocked here — connect a free VPN or add another public channel, then try again.".to_string()
            } else {
                format!("No configs could be fetched. Telegram may be blocked here (connect a free VPN and retry). Details: {}", f.join(" · "))
            };
            let _ = tx.send(VpnEvent::Error(msg));
            return;
        }
        let mut seen = std::collections::HashSet::new();
        let mut parsed: Vec<VpnServer> = Vec::new();
        for uri in all {
            if !seen.insert(uri.clone()) {
                continue;
            }
            if let Some(mut s) = parse_uri(&uri) {
                if !parsed.iter().any(|x| x.key == s.key) {
                    // Carry over historical scores.
                    if let Some(old) = known.iter().find(|k| k.key == s.key) {
                        s.success = old.success;
                        s.fail = old.fail;
                        s.fail_streak = old.fail_streak;
                        s.score = old.score;
                    }
                    parsed.push(s);
                }
            }
        }
        let parsed_count = parsed.len();
        if parsed.is_empty() {
            let _ = tx.send(VpnEvent::Error("Configs were found but none use a supported protocol (VLESS/Trojan/Shadowsocks with TCP or WebSocket transport).".into()));
            return;
        }
        let _ = tx.send(VpnEvent::Progress(format!("TCP-testing {parsed_count} configs in parallel…")));
        tcp_ping(&mut parsed);
        let tcp_live = parsed.len();
        if tcp_live == 0 {
            let _ = tx.send(VpnEvent::Error("Configs were found but none passed the live TCP test (is your internet/VPN working?).".into()));
            return;
        }
        let _ = tx.send(VpnEvent::Progress(format!("{tcp_live} TCP-live servers — real-testing through VPN core…")));
        let mut tested = real_ping(parsed, tx.clone());
        if tested.is_empty() {
            let _ = tx.send(VpnEvent::Error(format!("{tcp_live} servers accepted TCP but none completed a real proxy handshake. Try again or add more channels.")));
            return;
        }
        for s in &mut tested {
            s.score = score_of(s.ping(), s.success, s.fail);
        }
        tested.sort_by(|a, b| b.score.cmp(&a.score).then(a.ping().cmp(&b.ping())));
        let _ = tx.send(VpnEvent::Done { servers: tested, stats: format!("{parsed_count} parsed, {tcp_live} TCP-live") });
    });
}

pub fn write_leaf_config(server: &VpnServer, tunnel: bool, wintun: &std::path::Path, socks_port: u16, http_port: u16) -> String {
    let mut cfg = String::from("[General]\n");
    cfg.push_str("loglevel = warning\n");
    cfg.push_str(&format!("socks-interface = 127.0.0.1\nsocks-port = {socks_port}\n"));
    if http_port > 0 {
        cfg.push_str(&format!("http-interface = 127.0.0.1\nhttp-port = {http_port}\n"));
    }
    if tunnel {
        cfg.push_str("tun = auto\n");
        cfg.push_str(&format!("wintun = {}\n", wintun.to_string_lossy()));
        cfg.push_str("dns-server = 1.1.1.1, 8.8.8.8\n");
    }
    cfg.push_str("\n[Proxy]\nserver1 = ");
    cfg.push_str(&server.proxy_line);
    cfg.push_str("\n\n[Rule]\nFINAL, server1\n");
    cfg
}

fn hidden_command(exe: &std::path::Path, args: &[&str]) -> Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd
}

pub fn stop_leaf(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// Start (or restart) Leaf in browser SOCKS mode for the selected server. Returns the child
/// process and path of the generated config (reused for whole-device TUN helper).
pub fn start_leaf(server: &VpnServer) -> Result<(Child, PathBuf, PathBuf), String> {
    let (leaf, wintun) = extract_runtime()?;
    let dir = vpn_dir();
    let cfg = write_leaf_config(server, false, &wintun, 11080, 11081);
    let cfg_path = dir.join("active.conf");
    fs::write(&cfg_path, cfg).map_err(|e| format!("Cannot write VPN config: {e}"))?;
    let child = hidden_command(&leaf, &["-c", &cfg_path.to_string_lossy()])
        .spawn()
        .map_err(|e| format!("Could not start VPN core: {e}"))?;
    // Wait for the SOCKS port to accept connections.
    let deadline = Instant::now() + Duration::from_millis(3500);
    loop {
        if std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], 11080)), Duration::from_millis(120)).is_ok() {
            break;
        }
        if Instant::now() >= deadline {
            let mut c = Some(child);
            stop_leaf(&mut c);
            return Err("VPN core started but the server did not become reachable".into());
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    Ok((child, cfg_path, wintun))
}

/// Write a TUN-mode config for the helper and return its path.
pub fn prepare_tun_config(server: &VpnServer) -> Result<PathBuf, String> {
    let (_leaf, wintun) = extract_runtime()?;
    let dir = vpn_dir();
    let cfg = write_leaf_config(server, true, &wintun, 0, 0);
    let path = dir.join("tunnel.conf");
    fs::write(&path, cfg).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Elevated helper entrypoint (`RustaBrowser.exe --vpn-helper <config>`). It runs Leaf with TUN
/// and stops when the stop flag appears or the parent process exits.
pub fn run_helper(config: &str) -> i32 {
    let Ok((leaf, _)) = extract_runtime() else { return 1 };
    let stop = vpn_dir().join("stop_tun");
    let _ = fs::remove_file(&stop);
    let Ok(mut child) = hidden_command(&leaf, &["-c", config]).spawn() else { return 1 };
    let parent_pid: u32 = std::env::args().nth(3).and_then(|x| x.parse().ok()).unwrap_or(0);
    loop {
        std::thread::sleep(Duration::from_millis(500));
        if stop.exists() {
            break;
        }
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        if parent_pid != 0 {
            // If the browser process exited, never leave a system tunnel behind.
            let alive = unsafe {
                windows::Win32::System::Threading::OpenProcess(
                    windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    parent_pid,
                )
            };
            match alive {
                Ok(h) => unsafe {
                    let _ = windows::Win32::Foundation::CloseHandle(h);
                },
                Err(_) => break,
            }
        }
    }
    stop_leaf(&mut Some(child));
    let _ = fs::remove_file(&stop);
    0
}

fn is_admin() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
}

/// Request UAC elevation for the whole-device tunnel helper. Returns false when the user
/// cancels or elevation is unavailable.
pub fn launch_tun_helper(config: &std::path::Path) -> bool {
    use windows::core::PCWSTR;
    let exe = std::env::current_exe().unwrap_or_default();
    let exe_w: Vec<u16> = exe.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let params = format!("--vpn-helper \"{}\" {}", config.to_string_lossy(), std::process::id());
    let params_w: Vec<u16> = params.encode_utf16().chain(std::iter::once(0)).collect();
    let dir = vpn_dir();
    let dir_w: Vec<u16> = dir.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let r = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("runas"),
            PCWSTR(exe_w.as_ptr()),
            PCWSTR(params_w.as_ptr()),
            PCWSTR(dir_w.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    r.0 as isize > 32
}

pub fn signal_tunnel_stop() {
    let dir = vpn_dir();
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(dir.join("stop_tun"), b"stop");
}

pub fn admin_available() -> bool {
    is_admin()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vless_reality_and_ws() {
        let s = parse_uri("vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=none&security=reality&sni=cdn.example.com&pbk=abc123&sid=12&type=tcp&flow=xtls-rprx-vision#Germany%20%F0%9F%87%A9%F0%9F%87%AA").unwrap();
        assert_eq!(s.protocol, "VLESS");
        assert_eq!(s.host, "example.com");
        assert_eq!(s.port, 443);
        assert!(s.proxy_line.contains("reality=true"));
        assert!(s.proxy_line.contains("reality-public-key=\"abc123\""));
        assert_eq!(s.flag, "🇩🇪");
        assert!(parse_uri("vless://u@example.com:443?type=grpc&security=tls").is_none());
        let ws = parse_uri("vless://u@example.com:443?type=ws&security=tls&path=%2Fws&host=cdn.example.com#NL").unwrap();
        assert!(ws.proxy_line.contains("ws=true"));
        assert!(ws.proxy_line.contains("ws-path=\"/ws\""));
        assert!(ws.proxy_line.contains("tls=true"));
    }

    #[test]
    fn parses_trojan_and_ss() {
        let t = parse_uri("trojan://secret@example.com:443?sni=example.com&type=ws&path=/x#Turkey").unwrap();
        assert_eq!(t.protocol, "Trojan");
        assert!(t.proxy_line.starts_with("trojan, \"example.com\", 443, \"secret\""));
        assert!(t.proxy_line.contains("ws=true"));
        let plain = base64::engine::general_purpose::STANDARD.encode("aes-256-gcm:pass word");
        let uri = format!("ss://{}@example.com:8388#Japan", plain);
        let s = parse_uri(&uri).unwrap();
        assert_eq!(s.protocol, "Shadowsocks");
        assert!(s.proxy_line.contains("\"aes-256-gcm\""));
        assert!(parse_uri("ss://abc@example.com:8388?plugin=obfs-local").is_none());
    }

    #[test]
    fn extracts_uris_from_telegram_html() {
        let html = "x vless://u@a.com:443?type=tcp&amp;security=tls#Hi y vmess://abc trojan://p@b.com:443#X";
        let uris = extract_uris(html);
        assert!(uris.iter().any(|u| u.contains("vless://u@a.com:443?type=tcp&security=tls")));
        assert!(uris.iter().any(|u| u.starts_with("trojan://")));
    }

    #[test]
    fn channels_parser_ignores_comments_and_dupes() {
        let ch = parse_channels("# c\n@Foo\nhttps://t.me/bar/?x=1\nfoo\ninvalid name!\n");
        assert_eq!(ch, vec!["Foo".to_string(), "bar".to_string()]);
    }
}

const XRAY_GZ: &[u8] = include_bytes!("../tools/vpn/xray.exe.gz");

fn extract_xray() -> Result<PathBuf, String> {
    use std::io::{Read, Write};
    let dir = vpn_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exe = dir.join("xray.exe");
    if !exe.exists() || fs::metadata(&exe).map(|m| m.len()).unwrap_or(0) < 30_000_000 {
        let mut decoder = flate2::read::GzDecoder::new(XRAY_GZ);
        let mut bytes = Vec::with_capacity(36_000_000);
        decoder.read_to_end(&mut bytes).map_err(|e| format!("Cannot unpack VPN core: {e}"))?;
        let mut f = fs::File::create(&exe).map_err(|e| format!("Cannot write VPN core: {e}"))?;
        f.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    Ok(exe)
}

fn xray_stream(uri: &str) -> (serde_json::Value, String, Option<String>) {
    // Returns (streamSettings, network, flow)
    let Ok(u) = url::Url::parse(uri) else { return (serde_json::json!({}), "tcp".into(), None) };
    let m = query_map(&u);
    let net = first_opt(&m, &["type", "net"]);
    let network = if net == "ws" { "ws" } else { "tcp" };
    let security = first_opt(&m, &["security"]);
    let tls = security == "tls" || security == "reality";
    let mut stream = serde_json::Map::new();
    stream.insert("network".into(), serde_json::json!(network));
    if tls {
        stream.insert("security".into(), serde_json::json!(security));
        let sni = first_opt(&m, &["sni", "peer"]);
        let mut tls_map = serde_json::Map::new();
        if !sni.is_empty() {
            tls_map.insert("serverName".into(), serde_json::json!(sni));
        }
        if matches!(first_opt(&m, &["allowinsecure", "insecure"]).as_str(), "1" | "true") {
            tls_map.insert("allowInsecure".into(), serde_json::json!(true));
        }
        if security == "reality" {
            tls_map.insert("fingerprint".into(), serde_json::json!("chrome"));
            stream.insert("realitySettings".into(), serde_json::Value::Object({
                let mut r = serde_json::Map::new();
                r.insert("serverName".into(), serde_json::json!(first_opt(&m, &["sni", "peer"])));
                r.insert("publicKey".into(), serde_json::json!(first_opt(&m, &["pbk", "publickey"])));
                r.insert("shortId".into(), serde_json::json!(first_opt(&m, &["sid", "shortid"])));
                r.insert("fingerprint".into(), serde_json::json!("chrome"));
                r.insert("spiderX".into(), serde_json::json!("/"));
                r
            }));
        } else if !tls_map.is_empty() {
            stream.insert("tlsSettings".into(), serde_json::Value::Object(tls_map));
        }
    }
    if network == "ws" {
        let mut ws = serde_json::Map::new();
        ws.insert("path".into(), serde_json::json!(if first_opt(&m, &["path"]).is_empty() { "/".to_string() } else { first_opt(&m, &["path"]) }));
        let host = first_opt(&m, &["host"]);
        if !host.is_empty() {
            ws.insert("headers".into(), serde_json::json!({"Host": host}));
        }
        stream.insert("wsSettings".into(), serde_json::Value::Object(ws));
    }
    let flow = first_opt(&m, &["flow"]);
    (serde_json::Value::Object(stream), network.to_string(), if flow.is_empty() { None } else { Some(flow) })
}

fn xray_outbound(s: &VpnServer) -> Result<serde_json::Value, String> {
    let u = url::Url::parse(&s.uri).map_err(|e| e.to_string())?;
    let (stream, _net, flow) = xray_stream(&s.uri);
    let (protocol, settings) = match s.protocol.as_str() {
        "VLESS" => {
            let mut st = serde_json::json!({
                "address": s.host, "port": s.port,
                "id": decode(u.username()), "encryption": "none"
            });
            if let Some(f) = flow { st["flow"] = serde_json::json!(f); }
            ("vless", st)
        }
        "Trojan" => ("trojan", serde_json::json!({"address": s.host, "port": s.port, "password": decode(u.username())})),
        "Shadowsocks" => {
            // proxy_line: shadowsocks, "host", port, "method", "password"
            let parts: Vec<&str> = s.proxy_line.split(',').map(|x| x.trim().trim_matches('"')).collect();
            let method = parts.get(3).copied().unwrap_or("").to_string();
            let password = parts.get(4).copied().unwrap_or("").to_string();
            let method_x = match method.as_str() {
                "chacha20-ietf-poly1305" => "chacha20-poly1305",
                other => other,
            };
            ("shadowsocks", serde_json::json!({"address": s.host, "port": s.port, "method": method_x, "password": password}))
        }
        other => return Err(format!("Unsupported protocol {other}")),
    };
    Ok(serde_json::json!({"tag": "proxy", "protocol": protocol, "settings": settings, "streamSettings": stream}))
}

fn xray_config(server: &VpnServer, socks_port: u16, http_port: u16) -> Result<serde_json::Value, String> {
    let out = xray_outbound(server)?;
    Ok(serde_json::json!({
        "log": {"loglevel": "warning"},
        "inbounds": [{"tag": "socks", "listen": "127.0.0.1", "port": socks_port, "protocol": "socks", "settings": {"auth": "noauth", "udp": true}},
                     {"tag": "http", "listen": "127.0.0.1", "port": http_port, "protocol": "http", "settings": {}}],
        "outbounds": [out],
        "routing": {"rules": [{"type": "field", "inboundTag": ["socks", "http"], "outboundTag": "proxy"}]}
    }))
}

fn write_json_no_bom(path: &std::path::Path, value: &serde_json::Value) -> Result<(), String> {
    fs::write(path, serde_json::to_vec(value).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// Replace Leaf-based browser connect with the Xray core (supports IP literals, VLESS/Reality,
/// Trojan, Shadowsocks, WS/TLS, and gRPC via stream settings).
pub fn start_core(server: &VpnServer) -> Result<(Child, PathBuf, PathBuf), String> {
    let exe = extract_xray()?;
    let dir = vpn_dir();
    let cfg = xray_config(server, 11080, 11081)?;
    let cfg_path = dir.join("active.json");
    write_json_no_bom(&cfg_path, &cfg)?;
    let child = hidden_command(&exe, &["run", "-c", &cfg_path.to_string_lossy()])
        .spawn()
        .map_err(|e| format!("Could not start VPN core: {e}"))?;
    let deadline = Instant::now() + Duration::from_millis(3500);
    loop {
        if std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], 11080)), Duration::from_millis(120)).is_ok() {
            break;
        }
        if Instant::now() >= deadline {
            let mut c = Some(child);
            stop_leaf(&mut c);
            return Err("VPN core started but the proxy port did not open".into());
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    Ok((child, cfg_path, dir.join("wintun.dll")))
}

/// Performs an HTTP request for gstatic generate_204 through a local SOCKS5 port and returns
/// elapsed milliseconds when the proxy actually carried traffic.
fn socks_http_204(port: u16) -> Option<u32> {
    use std::io::{Read, Write};
    let start = Instant::now();
    let mut s = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(500)).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_millis(3200)));
    let _ = s.set_write_timeout(Some(Duration::from_millis(1500)));
    s.write_all(&[5, 1, 0]).ok()?;
    let mut hello = [0u8; 2];
    s.read_exact(&mut hello).ok()?;
    let host = b"www.gstatic.com";
    let mut req = vec![5, 1, 0, 3, host.len() as u8];
    req.extend_from_slice(host);
    req.extend_from_slice(&80u16.to_be_bytes());
    s.write_all(&req).ok()?;
    let mut rh = [0u8; 4];
    s.read_exact(&mut rh).ok()?;
    if rh[1] != 0 { return None; }
    let mut rest = [0u8; 2];
    match rh[3] {
        1 => { let mut b = [0u8; 4]; s.read_exact(&mut b).ok()?; }
        3 => { let mut l = [0u8; 1]; s.read_exact(&mut l).ok()?; let mut b = vec![0u8; l[0] as usize]; s.read_exact(&mut b).ok()?; }
        4 => { let mut b = [0u8; 16]; s.read_exact(&mut b).ok()?; }
        _ => return None,
    }
    s.read_exact(&mut rest).ok()?;
    s.write_all(b"GET /generate_204 HTTP/1.1\r\nHost: www.gstatic.com\r\nConnection: close\r\n\r\n").ok()?;
    let mut buf = [0u8; 64];
    let n = s.read(&mut buf).ok()?;
    let head = String::from_utf8_lossy(&buf[..n]);
    if head.contains("204") || head.contains("301") || head.contains("302") {
        Some(start.elapsed().as_millis().max(1) as u32)
    } else {
        None
    }
}

/// Real end-to-end probe through Xray for every TCP-live candidate, in parallel.
fn xray_real_ping(servers: Vec<VpnServer>, tx: Sender<VpnEvent>) -> Vec<VpnServer> {
    let Ok(exe) = extract_xray() else { return servers };
    let dir = vpn_dir();
    let total = servers.len();
    let queue: Mutex<VecDeque<usize>> = Mutex::new((0..total).collect());
    let results: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
    let progress = Mutex::new(0usize);
    let tx_ref = &tx;
    std::thread::scope(|scope| {
        for _ in 0..8.min(total) {
            let queue = &queue;
            let results = &results;
            let progress = &progress;
            let exe = &exe;
            let dir = &dir;
            let servers = &servers;
            scope.spawn(move || loop {
                let idx = { queue.lock().unwrap().pop_front() };
                let Some(i) = idx else { break };
                let port = 12100 + (i as u16 % 800);
                let cfg_path = dir.join(format!("probe-{i}.json"));
                let mut ms = 0u32;
                if let Ok(cfg) = xray_config(&servers[i], port, port + 1) {
                    if write_json_no_bom(&cfg_path, &cfg).is_ok() {
                        if let Ok(mut child) = hidden_command(exe, &["run", "-c", &cfg_path.to_string_lossy()]).spawn() {
                            let deadline = Instant::now() + Duration::from_millis(1400);
                            loop {
                                if std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(80)).is_ok() {
                                    break;
                                }
                                if Instant::now() >= deadline { break; }
                                std::thread::sleep(Duration::from_millis(40));
                            }
                            if let Some(v) = socks_http_204(port) { ms = v; }
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                    }
                }
                let _ = fs::remove_file(&cfg_path);
                if ms > 0 { results.lock().unwrap().push((i, ms)); }
                let mut n = progress.lock().unwrap();
                *n += 1;
                let _ = tx_ref.send(VpnEvent::Progress(format!("Real ping via VPN core {}/{}…", *n, total)));
            });
        }
    });
    let mut rows = results.into_inner().unwrap_or_default();
    rows.sort_by_key(|r| r.1);
    rows.drain(..).filter_map(|(i, ms)| {
        let mut s = servers[i].clone();
        s.real_ms = ms;
        Some(s)
    }).collect()
}

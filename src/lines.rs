//! Gatekeeper's own proxy core (mihomo) for the airport lines.
//!
//! * AI line, 127.0.0.1:18390: v2rayN hands the whole Google family and Antigravity to it, so every
//!   browser reaches Gemini through ONE airport exit (login, reCAPTCHA and chat from the same country).
//! * Download line, 127.0.0.1:18391: the download Edge (and any tool you point at it) uses cheap
//!   airport nodes for big downloads, so datasets don't eat VPS traffic. AI sites are refused there.
//!
//! Outbound is bound to the physical adapter, so airport traffic never enters v2rayN's TUN (no loop,
//! no VPS traffic). Nothing here touches v2rayN; switching nodes or subscriptions never restarts it,
//! which matters because a v2rayN core restart makes the Claude bodyguard close Claude.
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{paths, procs};

pub const AI_PORT: u16 = 18390;
pub const DL_PORT: u16 = 18391;
pub const API_PORT: u16 = 18399;
pub const TASK: &str = "GatekeeperLines";
pub const PROBE_URL: &str = "https://www.gstatic.com/generate_204";

/// Names that count as Gemini-capable regions for the AI line.
const AI_REGIONS: &str = "日本|新加坡|台湾|美国|JP|SG|TW|US|Japan|Singapore|Taiwan|United States";
/// Info rows, free trial and download-only nodes never serve the AI line.
const AI_EXCLUDE: &str = "下载|0\\.01|免费|剩余|到期|过期|官网|流量|重置";
const AI_AUTO: &str = "日本|JP|Japan";
/// Download auto-pick: x1 IEPL nodes. Measured 2026-11-17: they deliver 5-15 MB/s, while the
/// "下载专用 x0.01" nodes were dead and the 0.1x nodes ranged from 24 KB/s to 3.5 MB/s.
const DL_AUTO: &str = "IEPL";
const DL_AUTO_EXCLUDE: &str = "x2|x1\\.5|下载|剩余|到期|过期|官网|流量|重置";
const DL_EXCLUDE: &str = "剩余|到期|过期|官网|流量|重置";
/// Never carried by either airport line.
const REJECT_ALWAYS: [&str; 9] = ["anthropic.com", "claude.ai", "claude.com", "clau.de", "claudeusercontent.com", "openai.com", "chatgpt.com", "oaistatic.com", "oaiusercontent.com"];
/// Kept off the download line so AI sessions never change exit by accident.
const REJECT_DL: [&str; 6] = ["gemini.google.com", "aistudio.google.com", "antigravity.google", "generativelanguage.googleapis.com", "cloudcode-pa.googleapis.com", "notebooklm.google.com"];

pub const AUTO_AI: &str = "AI-Auto";
pub const AUTO_DL: &str = "DL-Auto";

pub fn root() -> PathBuf { paths::data() }
pub fn core_dir() -> PathBuf { root().join("mihomo") }
pub fn core_exe() -> PathBuf { core_dir().join("mihomo.exe") }
pub fn config_path() -> PathBuf { core_dir().join("config.yaml") }
pub fn store_path() -> PathBuf { root().join(r"lines\store.json") }
pub fn edge_profile() -> PathBuf { root().join(r"download-edge\profile") }
pub fn downloads_dir() -> PathBuf { root().join("downloads") }
/// Optional one-time import: a `providers.json` in the older download tool's format, dropped here.
pub fn import_path() -> PathBuf { root().join(r"lines\import-providers.json") }

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Provider {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}
fn yes() -> bool { true }

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Store {
    #[serde(default)]
    pub providers: Vec<Provider>,
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub iface: String,
}

pub fn random_hex(n: usize) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut s = String::new();
    while s.len() < n {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        h.write_u32(std::process::id());
        s.push_str(&format!("{:016x}", h.finish()));
    }
    s.truncate(n);
    s
}

pub fn load_store() -> Store {
    if let Some(v) = paths::read_text(&store_path()).and_then(|t| serde_json::from_str::<Store>(&t).ok()) {
        return v;
    }
    let s = import_legacy();
    let _ = save_store(&s);
    s
}

pub fn save_store(s: &Store) -> std::io::Result<()> {
    let p = store_path();
    if let Some(d) = p.parent() { std::fs::create_dir_all(d)?; }
    paths::write_atomic(&p, &serde_json::to_string_pretty(s).unwrap_or_default())
}

/// First run: if an old-format providers.json was dropped at `import_path()`, take its subscriptions
/// and seed mihomo's provider cache with the nodes it had, so the lines work before the first refresh.
pub fn import_legacy() -> Store {
    let mut s = Store { secret: random_hex(32), ..Default::default() };
    let Some(v) = paths::read_json(&import_path()) else { return s };
    let _ = std::fs::create_dir_all(core_dir().join("providers"));
    for p in v.get("providers").and_then(Value::as_array).into_iter().flatten() {
        let id = p.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let name = p.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() || name.is_empty() { continue; }
        let nodes = p.get("nodes").and_then(Value::as_array).cloned().unwrap_or_default();
        if !nodes.is_empty() {
            let _ = std::fs::write(core_dir().join("providers").join(format!("{id}.yaml")), json!({ "proxies": nodes }).to_string());
        }
        s.providers.push(Provider { id, name, url: p.get("url").and_then(Value::as_str).unwrap_or("").to_string(), enabled: !nodes.is_empty() });
    }
    s
}

/// Provider names become node-name prefixes and YAML keys; keep them short and plain.
pub fn clean_name(n: &str) -> String {
    let t: String = n.chars().filter(|c| !c.is_control() && !"·:#\"'`".contains(*c)).collect();
    t.trim().chars().take(24).collect()
}

/// The full mihomo configuration (JSON is valid YAML). Pure, so it is unit-tested.
pub fn gen_config(s: &Store) -> Value {
    let enabled: Vec<&Provider> = s.providers.iter().filter(|p| p.enabled).collect();
    let mut providers = serde_json::Map::new();
    for p in &enabled {
        let mut v = json!({
            "path": format!("./providers/{}.yaml", p.id),
            "health-check": { "enable": true, "url": PROBE_URL, "interval": 600, "timeout": 5000, "lazy": false },
            "override": { "additional-prefix": format!("{} · ", p.name) },
        });
        if p.url.starts_with("http") {
            v["type"] = json!("http");
            v["url"] = json!(p.url);
            v["interval"] = json!(43200);
            v["proxy"] = json!("DIRECT");
        } else {
            v["type"] = json!("file");
        }
        providers.insert(p.name.clone(), v);
    }
    let names: Vec<&str> = enabled.iter().map(|p| p.name.as_str()).collect();
    let groups = if names.is_empty() {
        json!([
            { "name": "AI", "type": "select", "proxies": ["REJECT"] },
            { "name": "DL", "type": "select", "proxies": ["REJECT"] },
        ])
    } else {
        let auto = |name: &str, filter: &str, exclude: &str| json!({
            "name": name, "type": "url-test", "use": names, "filter": filter, "exclude-filter": exclude,
            "url": PROBE_URL, "interval": 300, "tolerance": 120, "lazy": false, "timeout": 5000,
        });
        json!([
            { "name": "AI", "type": "select", "proxies": [AUTO_AI], "use": names, "filter": AI_REGIONS, "exclude-filter": AI_EXCLUDE },
            { "name": "DL", "type": "select", "proxies": [AUTO_DL], "use": names, "exclude-filter": DL_EXCLUDE },
            auto(AUTO_AI, AI_AUTO, AI_EXCLUDE),
            auto(AUTO_DL, DL_AUTO, DL_AUTO_EXCLUDE),
        ])
    };
    let rej = |list: &[&str]| list.iter().map(|d| format!("DOMAIN-SUFFIX,{d},REJECT")).collect::<Vec<_>>();
    let mut ai_rules = rej(&REJECT_ALWAYS);
    ai_rules.push("MATCH,AI".into());
    let mut dl_rules = rej(&REJECT_ALWAYS);
    dl_rules.extend(rej(&REJECT_DL));
    dl_rules.push("IP-CIDR,160.79.104.0/21,REJECT,no-resolve".into());
    dl_rules.push("MATCH,DL".into());
    let iface = if s.iface.is_empty() { "WLAN".to_string() } else { s.iface.clone() };
    json!({
        "log-level": "warning",
        "ipv6": false,
        "allow-lan": false,
        "bind-address": "127.0.0.1",
        "find-process-mode": "off",
        "geo-auto-update": false,
        "interface-name": iface,
        "external-controller": format!("127.0.0.1:{API_PORT}"),
        "secret": s.secret,
        "profile": { "store-selected": true, "store-fake-ip": false },
        // Plain UDP DNS to other adapters is blocked by the TUN's leak guard; DoH over 443 is not.
        "dns": {
            "enable": true, "ipv6": false, "enhanced-mode": "normal", "respect-rules": false,
            "default-nameserver": ["https://223.5.5.5/dns-query"],
            "nameserver": ["https://223.5.5.5/dns-query", "https://1.12.12.12/dns-query"],
        },
        "proxy-providers": providers,
        "proxy-groups": groups,
        "listeners": [
            { "name": "ai-in", "type": "mixed", "listen": "127.0.0.1", "port": AI_PORT, "rule": "ai", "udp": false },
            { "name": "dl-in", "type": "mixed", "listen": "127.0.0.1", "port": DL_PORT, "rule": "dl", "udp": true },
        ],
        // No DIRECT anywhere: a direct Google connection would re-enter v2rayN's TUN and loop back here.
        "sub-rules": { "ai": ai_rules, "dl": dl_rules },
        "rules": ["MATCH,REJECT"],
    })
}

/// The adapter that carries the default route, skipping tunnels (v2rayN's xray_tun and friends).
pub fn detect_iface() -> Option<String> {
    let script = "Get-NetRoute -DestinationPrefix 0.0.0.0/0 -ErrorAction SilentlyContinue | Sort-Object { $_.RouteMetric + $_.InterfaceMetric } | ForEach-Object { Get-NetAdapter -InterfaceIndex $_.ifIndex -ErrorAction SilentlyContinue } | Where-Object { $_.Status -eq 'Up' -and $_.InterfaceDescription -notmatch 'Wintun|TAP-|WireGuard|Hyper-V|Tunnel|VPN' -and $_.Name -notmatch 'tun' } | Select-Object -First 1 -ExpandProperty Name";
    let o = procs::run(&paths::powershell(), &["-NoProfile".into(), "-Command".into(), script.into()], Duration::from_secs(20));
    let n = o.stdout.trim().to_string();
    (o.code == 0 && !n.is_empty() && !n.contains('\n')).then_some(n)
}

pub fn write_config(s: &Store) -> Result<(), String> {
    std::fs::create_dir_all(core_dir().join("providers")).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(&gen_config(s)).unwrap_or_default();
    let tmp = core_dir().join("config.test.yaml");
    std::fs::write(&tmp, &text).map_err(|e| e.to_string())?;
    let o = procs::run(&core_exe(), &["-t".into(), "-d".into(), core_dir().display().to_string(), "-f".into(), tmp.display().to_string()], Duration::from_secs(20));
    let _ = std::fs::remove_file(&tmp);
    if o.code != 0 || !o.stdout.contains("successful") {
        let why = o.stdout.lines().chain(o.stderr.lines()).find(|l| l.contains("level=error") || l.contains("rror")).unwrap_or("配置校验失败").to_string();
        return Err(format!("线路配置未通过校验：{}", why.chars().take(160).collect::<String>()));
    }
    paths::write_atomic(&config_path(), &text).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- controller API (via curl)

fn api(s: &Store, method: &str, path: &str, body: Option<&str>, timeout_s: u64) -> Result<Value, String> {
    let mut a: Vec<String> = vec![
        "--silent".into(), "--noproxy".into(), "*".into(), "--max-time".into(), timeout_s.to_string(),
        "-X".into(), method.into(), "-H".into(), format!("Authorization: Bearer {}", s.secret),
        "--write-out".into(), "\n%{http_code}".into(),
    ];
    if let Some(b) = body { a.extend(["-H".into(), "Content-Type: application/json".into(), "--data-binary".into(), b.to_string()]); }
    a.push(format!("http://127.0.0.1:{API_PORT}{path}"));
    let o = procs::run(&paths::curl(), &a, Duration::from_secs(timeout_s + 3));
    if o.code != 0 { return Err("线路内核未响应".into()); }
    let (text, code) = o.stdout.rsplit_once('\n').unwrap_or(("", o.stdout.as_str()));
    let code: u16 = code.trim().parse().unwrap_or(0);
    let v: Value = serde_json::from_str(text.trim()).unwrap_or(Value::Null);
    if (200..300).contains(&code) { Ok(v) } else { Err(v.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or(format!("线路内核返回 HTTP {code}"))) }
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[derive(Clone, Serialize, Debug, Default)]
pub struct Member { pub name: String, pub delay: Option<u32> }

#[derive(Clone, Serialize, Debug, Default)]
pub struct Line {
    pub selected: String,
    /// The concrete node in use (resolves the auto group).
    pub node: String,
    pub members: Vec<Member>,
}

#[derive(Clone, Serialize, Debug, Default)]
pub struct ProviderInfo { pub name: String, pub enabled: bool, pub nodes: usize, pub updated: String, pub has_url: bool }

#[derive(Clone, Serialize, Debug, Default)]
pub struct Status {
    pub running: bool,
    pub ai: Line,
    pub dl: Line,
    pub providers: Vec<ProviderInfo>,
    pub task: String,
    pub error: String,
}

fn last_delay(p: &Value) -> Option<u32> {
    let d = p.get("history").and_then(Value::as_array).and_then(|h| h.last()).and_then(|x| x.get("delay")).and_then(Value::as_u64)?;
    (d > 0).then_some(d as u32)
}

fn read_line(all: &Value, group: &str) -> Line {
    let g = &all[group];
    let selected = g.get("now").and_then(Value::as_str).unwrap_or("").to_string();
    let mut node = selected.clone();
    for _ in 0..3 {
        match all.get(&node).and_then(|p| p.get("now")).and_then(Value::as_str) { Some(n) if !n.is_empty() => node = n.to_string(), _ => break }
    }
    let members = g.get("all").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
        .map(|n| Member { name: n.to_string(), delay: all.get(n).and_then(last_delay) }).collect();
    Line { selected, node, members }
}

pub fn status() -> Status {
    let s = load_store();
    let mut st = Status { task: task_state(), ..Default::default() };
    match api(&s, "GET", "/proxies", None, 5) {
        Ok(v) => {
            st.running = true;
            let all = &v["proxies"];
            st.ai = read_line(all, "AI");
            st.dl = read_line(all, "DL");
        }
        Err(e) => st.error = e,
    }
    let pv = if st.running { api(&s, "GET", "/providers/proxies", None, 5).unwrap_or(Value::Null) } else { Value::Null };
    for p in &s.providers {
        let info = &pv["providers"][&p.name];
        let nodes = info.get("proxies").and_then(Value::as_array).map(|a| a.len())
            .unwrap_or_else(|| cached_count(&p.id));
        let updated = info.get("updatedAt").and_then(Value::as_str).map(|t| t.get(..16).unwrap_or(t).replace('T', " ")).unwrap_or_default();
        st.providers.push(ProviderInfo { name: p.name.clone(), enabled: p.enabled, nodes, updated, has_url: p.url.starts_with("http") });
    }
    st
}

fn cached_count(id: &str) -> usize {
    paths::read_json(&core_dir().join("providers").join(format!("{id}.yaml")))
        .and_then(|v| v.get("proxies").and_then(Value::as_array).map(|a| a.len())).unwrap_or(0)
}

/// Switch a line's node. Open connections are closed so the next request already uses it.
pub fn select(group: &str, name: &str) -> Result<(), String> {
    let s = load_store();
    api(&s, "PUT", &format!("/proxies/{}", enc(group)), Some(&json!({ "name": name }).to_string()), 5)?;
    let _ = api(&s, "DELETE", "/connections", None, 5);
    Ok(())
}

/// Latency of every node in a group, in one round (mihomo tests them in parallel).
pub fn test_group(group: &str) -> Result<Vec<Member>, String> {
    let s = load_store();
    let v = api(&s, "GET", &format!("/group/{}/delay?timeout=4000&url={}", enc(group), enc(PROBE_URL)), None, 20)?;
    let mut out: Vec<Member> = v.as_object().into_iter().flatten()
        .map(|(k, d)| Member { name: k.clone(), delay: d.as_u64().filter(|x| *x > 0).map(|x| x as u32) }).collect();
    out.sort_by_key(|m| m.delay.unwrap_or(u32::MAX));
    Ok(out)
}

/// Smart pick: measure, then hand the line to its auto group (which keeps following the fastest
/// suitable node) and report which node that is.
pub fn smart(group: &str) -> Result<String, String> {
    let auto = if group == "AI" { AUTO_AI } else { AUTO_DL };
    let tested = test_group(auto)?;
    let best = tested.iter().find(|m| m.delay.is_some()).ok_or("所有候选节点都测速失败，请更新订阅或换一个订阅")?;
    select(group, auto)?;
    Ok(format!("{} · {}ms", best.name, best.delay.unwrap_or(0)))
}

pub fn update_providers() -> Result<usize, String> {
    let s = load_store();
    let mut ok = 0;
    let mut errs = Vec::new();
    for p in s.providers.iter().filter(|p| p.enabled && p.url.starts_with("http")) {
        match api(&s, "PUT", &format!("/providers/proxies/{}", enc(&p.name)), None, 40) {
            Ok(_) => ok += 1,
            Err(e) => errs.push(format!("{}：{e}", p.name)),
        }
    }
    if errs.is_empty() { Ok(ok) } else { Err(errs.join("；")) }
}

/// Apply a changed store: regenerate, validate, hot-reload the running core.
pub fn apply(s: &Store) -> Result<(), String> {
    save_store(s).map_err(|e| e.to_string())?;
    write_config(s)?;
    let body = json!({ "path": config_path().display().to_string() }).to_string();
    api(s, "PUT", "/configs?force=true", Some(&body), 15).map(|_| ())
}

pub fn set_provider_enabled(name: &str, on: bool) -> Result<(), String> {
    let mut s = load_store();
    let p = s.providers.iter_mut().find(|p| p.name == name).ok_or("找不到这个订阅")?;
    p.enabled = on;
    if !s.providers.iter().any(|p| p.enabled) { return Err("至少保留一个订阅".into()); }
    apply(&s)
}

pub fn add_provider(name: &str, url: &str) -> Result<(), String> {
    let name = clean_name(name);
    let url = url.trim();
    if name.is_empty() { return Err("请填写订阅名称".into()); }
    if !(url.starts_with("https://") || url.starts_with("http://")) { return Err("订阅地址应以 http:// 或 https:// 开头".into()); }
    let mut s = load_store();
    if s.providers.iter().any(|p| p.name == name) { return Err("已有同名订阅".into()); }
    s.providers.push(Provider { id: random_hex(32), name, url: url.to_string(), enabled: true });
    apply(&s)
}

pub fn remove_provider(name: &str) -> Result<(), String> {
    let mut s = load_store();
    let before = s.providers.len();
    let id = s.providers.iter().find(|p| p.name == name).map(|p| p.id.clone());
    s.providers.retain(|p| p.name != name);
    if s.providers.len() == before { return Err("找不到这个订阅".into()); }
    if !s.providers.iter().any(|p| p.enabled) { return Err("至少保留一个启用的订阅".into()); }
    apply(&s)?;
    if let Some(id) = id { let _ = std::fs::remove_file(core_dir().join("providers").join(format!("{id}.yaml"))); }
    Ok(())
}

// ---------------------------------------------------------------- exit check

#[derive(Clone, Serialize, Debug, Default)]
pub struct Exit { pub ip: String, pub country: String }

pub fn exit_of(port: u16) -> Result<Exit, String> {
    let mut last = String::new();
    for i in 0..3 {
        if i > 0 { std::thread::sleep(Duration::from_millis(200)); }
        let o = procs::run(&paths::curl(), &["--silent".into(), "--max-time".into(), "8".into(), "-x".into(), format!("socks5h://127.0.0.1:{port}"), "https://api.ipify.org".into()], Duration::from_secs(10));
        if o.code == 0 {
            if let Ok(ip) = o.stdout.trim().parse::<std::net::IpAddr>() {
                let c = procs::run(&paths::curl(), &["--silent".into(), "--max-time".into(), "8".into(), "-x".into(), format!("socks5h://127.0.0.1:{port}"), format!("https://ipinfo.io/{ip}/country")], Duration::from_secs(10));
                let valid = |o: &procs::Output| { let cc = o.stdout.trim(); (o.code == 0 && cc.len() == 2 && cc.chars().all(|x| x.is_ascii_alphabetic())).then(|| cc.to_string()) };
                // The lookup service sometimes refuses airport exits; ask it directly about the same IP.
                let country = valid(&c).or_else(|| {
                    let d = procs::run(&paths::curl(), &["--silent".into(), "--max-time".into(), "8".into(), format!("https://ipinfo.io/{ip}/country")], Duration::from_secs(10));
                    valid(&d)
                }).unwrap_or_default();
                return Ok(Exit { ip: ip.to_string(), country });
            }
        }
        last = format!("curl {}", o.code);
    }
    Err(format!("3 次都没取得出口（{last}）"))
}

pub fn port_open(port: u16) -> bool {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_ok()
}

// ---------------------------------------------------------------- daemon and its scheduled task

/// `Gatekeeper.exe --lines-daemon`: keeps mihomo running. Started at logon by the GatekeeperLines
/// task. The core is put in a kill-on-close job, so ending the task also ends the core.
pub fn run_daemon() {
    let Some(_one) = crate::win::SingleInstance::acquire("Local\\Gatekeeper.Lines") else { return };
    let job = crate::win::KillOnCloseJob::new();
    let mut backoff = 2u64;
    loop {
        let mut s = load_store();
        if let Some(i) = detect_iface() { if i != s.iface { s.iface = i; let _ = save_store(&s); } }
        if s.secret.is_empty() { s.secret = random_hex(32); let _ = save_store(&s); }
        if let Err(e) = write_config(&s) {
            daemon_log(&e);
            if !config_path().exists() { std::thread::sleep(Duration::from_secs(30)); continue; }
        }
        let started = std::time::Instant::now();
        match spawn_core() {
            Ok(mut child) => {
                if let Some(j) = &job { j.assign(&child); }
                daemon_log(&format!("core started pid {}", child.id()));
                let code = child.wait().map(|c| c.code().unwrap_or(-1)).unwrap_or(-1);
                daemon_log(&format!("core exited {code}"));
            }
            Err(e) => daemon_log(&format!("core start failed: {e}")),
        }
        if started.elapsed() > Duration::from_secs(120) { backoff = 2; }
        std::thread::sleep(Duration::from_secs(backoff));
        backoff = (backoff * 2).min(60);
    }
}

fn spawn_core() -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    let log = core_dir().join("core.log");
    if std::fs::metadata(&log).map(|m| m.len() > 2_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&log, core_dir().join("core.old.log"));
    }
    let out = std::fs::OpenOptions::new().create(true).append(true).open(&log)?;
    let err = out.try_clone()?;
    std::process::Command::new(core_exe())
        .args(["-d", &core_dir().display().to_string(), "-f", &config_path().display().to_string()])
        .current_dir(core_dir())
        .stdin(std::process::Stdio::null()).stdout(out).stderr(err)
        .creation_flags(procs::CREATE_NO_WINDOW)
        .spawn()
}

pub fn daemon_log(line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(core_dir().join("daemon.log")) {
        let _ = writeln!(f, "{} {}", paths::now_stamp(), line);
    }
}

fn task_xml(exe: &str, user: &str) -> String {
    format!(r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Gatekeeper 线路内核（AI 线路 127.0.0.1:{AI_PORT}，下载线路 127.0.0.1:{DL_PORT}）</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>true</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>6</Priority>
    <RestartOnFailure><Interval>PT1M</Interval><Count>999</Count></RestartOnFailure>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--lines-daemon</Arguments></Exec></Actions>
</Task>"#)
}

fn schtasks(args: &[&str]) -> procs::Output {
    let a: Vec<String> = args.iter().map(|x| x.to_string()).collect();
    procs::run(std::path::Path::new(r"C:\Windows\System32\schtasks.exe"), &a, Duration::from_secs(20))
}

/// Register (or refresh) the logon task and start it now.
pub fn install_task() -> Result<(), String> {
    let exe = paths::base().join("Gatekeeper.exe");
    if !exe.exists() { return Err("找不到已安装的 Gatekeeper.exe".into()); }
    let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
    let xml = task_xml(&exe.display().to_string(), &user);
    let f = core_dir().join("task.xml");
    let utf16: Vec<u8> = std::iter::once(0xFEFFu16).chain(xml.encode_utf16()).flat_map(|u| u.to_le_bytes()).collect();
    std::fs::write(&f, utf16).map_err(|e| e.to_string())?;
    let o = schtasks(&["/Create", "/TN", TASK, "/XML", &f.display().to_string(), "/F"]);
    let _ = std::fs::remove_file(&f);
    if o.code != 0 { return Err(format!("注册计划任务失败：{}", o.stderr.trim())); }
    let o = schtasks(&["/Run", "/TN", TASK]);
    if o.code != 0 { return Err(format!("启动计划任务失败：{}", o.stderr.trim())); }
    Ok(())
}

pub fn restart_task() -> Result<(), String> {
    let _ = schtasks(&["/End", "/TN", TASK]);
    std::thread::sleep(Duration::from_millis(800));
    let o = schtasks(&["/Run", "/TN", TASK]);
    if o.code != 0 { return Err(format!("启动计划任务失败：{}", o.stderr.trim())); }
    Ok(())
}

/// "未安装" | "运行中" | "已停止" | other status text.
pub fn task_state() -> String {
    let o = schtasks(&["/Query", "/TN", TASK, "/FO", "CSV", "/NH"]);
    if o.code != 0 { return "未安装".into(); }
    let line = o.stdout.lines().find(|l| l.contains(TASK)).unwrap_or("");
    let status = line.rsplit(',').next().unwrap_or("").trim_matches('"').trim().to_string();
    match status.as_str() { "Running" | "正在运行" => "运行中".into(), "Ready" | "就绪" => "已停止".into(), "" => "未知".into(), s => s.into() }
}

// ---------------------------------------------------------------- download Edge

pub fn edge_exe() -> Option<PathBuf> {
    [r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"]
        .iter().map(PathBuf::from).find(|p| p.exists())
}

pub fn edge_args(url: &str) -> Vec<String> {
    vec![
        format!("--user-data-dir={}", edge_profile().display()),
        format!("--proxy-server=socks5://127.0.0.1:{DL_PORT}"),
        "--disable-quic".into(),
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into(),
        // 256 MB cap so the profile doesn't grow back to gigabytes of cache.
        "--disk-cache-size=268435456".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        url.into(),
    ]
}

/// A fresh profile gets its download folder set to the data drive before the first start.
fn seed_profile() {
    let prefs = edge_profile().join(r"Default\Preferences");
    if prefs.exists() { return; }
    let _ = std::fs::create_dir_all(prefs.parent().unwrap());
    let dir = downloads_dir().display().to_string();
    let _ = std::fs::write(&prefs, json!({ "download": { "default_directory": dir, "directory_upgrade": true }, "savefile": { "default_directory": dir } }).to_string());
}

pub fn open_download_edge() -> Result<(), String> {
    if !port_open(DL_PORT) { return Err("下载线路没有运行，先在线路页启动线路内核".into()); }
    let exe = edge_exe().ok_or("找不到 Microsoft Edge")?;
    let _ = std::fs::create_dir_all(downloads_dir());
    seed_profile();
    let start = root().join(r"download-edge\start.html");
    let url = if start.exists() { format!("file:///{}", start.display().to_string().replace('\\', "/")) } else { "about:blank".into() };
    std::process::Command::new(exe).args(edge_args(&url)).spawn().map(|_| ()).map_err(|e| format!("无法启动 Edge：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(enabled: &[bool]) -> Store {
        Store {
            providers: enabled.iter().enumerate().map(|(i, e)| Provider { id: format!("id{i}"), name: format!("P{i}"), url: format!("https://sub.example/{i}"), enabled: *e }).collect(),
            secret: "s".into(),
            iface: "WLAN".into(),
        }
    }
    fn rules(c: &Value, k: &str) -> Vec<String> { c["sub-rules"][k].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect() }

    #[test] fn listeners_loopback_only() {
        let c = gen_config(&store(&[true]));
        for l in c["listeners"].as_array().unwrap() { assert_eq!(l["listen"], "127.0.0.1"); }
        assert_eq!(c["external-controller"], format!("127.0.0.1:{API_PORT}"));
        assert_eq!(c["allow-lan"], false);
        assert_eq!(c["interface-name"], "WLAN");
    }
    #[test] fn no_direct_anywhere() {
        let c = gen_config(&store(&[true, true]));
        let text = c["sub-rules"].to_string() + &c["rules"].to_string() + &c["proxy-groups"].to_string();
        assert!(!text.contains("DIRECT"), "{text}");
    }
    #[test] fn ai_rejects_claude_and_openai_then_ai() {
        let r = rules(&gen_config(&store(&[true])), "ai");
        assert!(r.contains(&"DOMAIN-SUFFIX,claude.ai,REJECT".to_string()) && r.contains(&"DOMAIN-SUFFIX,anthropic.com,REJECT".to_string()) && r.contains(&"DOMAIN-SUFFIX,openai.com,REJECT".to_string()));
        assert_eq!(r.last().unwrap(), "MATCH,AI");
        assert!(!r.iter().any(|x| x.contains("google")));
    }
    #[test] fn download_line_refuses_ai_sites() {
        let r = rules(&gen_config(&store(&[true])), "dl");
        assert!(r.contains(&"DOMAIN-SUFFIX,gemini.google.com,REJECT".to_string()) && r.contains(&"DOMAIN-SUFFIX,claude.ai,REJECT".to_string()));
        assert_eq!(r.last().unwrap(), "MATCH,DL");
    }
    #[test] fn only_enabled_providers_and_prefixed() {
        let c = gen_config(&store(&[true, false]));
        let p = c["proxy-providers"].as_object().unwrap();
        assert!(p.contains_key("P0") && !p.contains_key("P1"));
        assert_eq!(p["P0"]["override"]["additional-prefix"], "P0 · ");
        assert_eq!(p["P0"]["path"], "./providers/id0.yaml");
        assert_eq!(c["proxy-groups"][0]["use"], json!(["P0"]));
    }
    #[test] fn no_providers_still_valid_shape() {
        let c = gen_config(&store(&[false]));
        assert_eq!(c["proxy-groups"][0]["proxies"], json!(["REJECT"]));
    }
    #[test] fn ai_filter_excludes_download_and_free_nodes() {
        let c = gen_config(&store(&[true]));
        let ex = c["proxy-groups"][0]["exclude-filter"].as_str().unwrap();
        for n in ["日本S05 | 下载专用 | x0.01", "免费-日本1", "剩余流量：10G"] {
            assert!(ex.split('|').any(|k| n.contains(&k.replace("\\.", "."))), "{n}");
        }
    }
    #[test] fn names_cleaned() { assert_eq!(clean_name(" a·b:c\"d "), "abcd"); }
    #[test] fn edge_uses_download_port_and_cache_cap() {
        let a = edge_args("about:blank");
        assert!(a.contains(&format!("--proxy-server=socks5://127.0.0.1:{DL_PORT}")));
        assert!(a.iter().any(|x| x.starts_with("--disk-cache-size=")));
    }
    #[test] fn url_encoding() { assert_eq!(enc("AI Auto/日"), "AI%20Auto%2F%E6%97%A5"); }
}

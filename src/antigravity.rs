//! Antigravity line, verified before launch. Old layout: v2rayN's dedicated inbound 127.0.0.1:7891.
//! Gatekeeper layout: Gatekeeper's own AI line on 127.0.0.1:18390 (same exit as Gemini).
//! Ported from the former AntigravitySentry C# engine; behaviour and wording kept.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::{lines, paths, procs, v2patch};

pub const LEGACY_PROXY: &str = "http://127.0.0.1:7891";
pub const GK_PROXY: &str = "http://127.0.0.1:18390";
pub const NO_PROXY: &str = "localhost,127.0.0.1,::1";
const DEFAULT_CONFIG: &str = r"D:\v2rayN-windows-64\binConfigs\config.json";

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug)]
pub enum State { Ok, Warn, Fail, Pending }

#[derive(Clone, Serialize, Debug)]
pub struct Row { pub name: String, pub detail: String, pub state: State }

impl Row {
    fn new(name: &str, detail: impl Into<String>, state: State) -> Self { Row { name: name.into(), detail: detail.into(), state } }
}

#[derive(Clone, Serialize, Debug, Default)]
pub struct Report {
    pub rows: Vec<Row>,
    pub ready: bool,
    pub local_ready: bool,
    pub app_running: bool,
    pub app_protected: bool,
    pub app_pid: u32,
    pub node: String,
    pub ip: String,
    pub checked: String,
    pub summary: String,
    pub bodyguard_mode: String,
    pub app_detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct Audit {
    pub healthy: bool,
    pub owned_listener: bool,
    pub tcp_reachable: bool,
    pub detail: String,
    pub bodyguard_mode: String,
    pub core_pid: u32,
}
impl Audit { pub fn all_ok(&self) -> bool { self.healthy && self.owned_listener && self.tcp_reachable } }

#[derive(Clone, Debug, Default)]
pub struct AppState { pub running: bool, pub protected: bool, pub main_pid: u32, pub detail: String }

pub fn app_path() -> PathBuf { paths::local_appdata().join(r"Programs\antigravity\Antigravity.exe") }

fn sidecar_loader() -> PathBuf { paths::home().join(r".gemini\antigravity\lib\node_modules\sidecar_sdk\register_loader.js") }

pub fn resolve_config_path() -> PathBuf {
    if let Some(s) = paths::read_json(&paths::base().join("proxy-settings.json")) {
        if let Some(root) = s.get("v2rayNRoot").and_then(Value::as_str).filter(|r| !r.is_empty()) {
            let c = Path::new(root).join(r"binConfigs\config.json");
            if c.exists() { return c; }
        }
    }
    PathBuf::from(DEFAULT_CONFIG)
}

pub(crate) fn s(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}
pub(crate) fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] { v.get(k).and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[]) }
pub(crate) fn has(v: &Value, k: &str, wanted: &str) -> bool { arr(v, k).iter().any(|x| x.as_str() == Some(wanted)) }

/// Validates the v2rayN config and returns the dedicated node name.
pub fn validate_config(c: &Value) -> Result<String, String> {
    if !c.is_object() { return Err("配置文件为空或格式无效。".into()); }
    let mut listener = None;
    let (mut count, mut port_count) = (0, 0);
    for i in arr(c, "inbounds") {
        if s(i, "port") == "7891" { port_count += 1; }
        if s(i, "tag") == "socks2" { listener = Some(i); count += 1; }
    }
    let ok_listener = listener.map(|l| s(l, "listen") == "127.0.0.1" && s(l, "port") == "7891" && s(l, "protocol") == "mixed").unwrap_or(false);
    if count != 1 || port_count != 1 || !ok_listener { return Err("缺少已核验的 127.0.0.1:7891 专用入口。".into()); }
    let routing = c.get("routing").filter(|r| r.is_object()).ok_or("配置缺少 routing 规则节点。")?;
    let mut target = None;
    let mut claude_before = false;
    for r in arr(routing, "rules") {
        if has(r, "process", "Claude") && has(r, "process", "claude") && s(r, "outboundTag") == "proxy" { claude_before = true; }
        if has(r, "inboundTag", "socks2") { target = Some(r); break; }
    }
    let target = match target { Some(t) if claude_before && has(t, "domain", "domain:googleapis.com") => t, _ => return Err("专用入口或 Claude 优先规则不符合预期。".into()) };
    if has(target, "domain", "domain:claude.ai") || has(target, "domain", "domain:anthropic.com") {
        return Err("专用入口规则包含受 Claude 保护的域名。".into());
    }
    let tag = s(target, "outboundTag");
    if matches!(tag.as_str(), "proxy" | "direct" | "block") || !tag.contains("-proxy-") {
        return Err("专用入口没有绑定已核验的 ikuuu 出站。".into());
    }
    let node = arr(c, "outbounds").iter().filter(|o| s(o, "tag") == tag).last();
    if node.map(|n| s(n, "protocol") != "shadowsocks").unwrap_or(true) { return Err("专用节点不存在或类型发生变化。".into()); }
    Ok(tag[tag.find("-proxy-").unwrap() + 7..].to_string())
}

/// The proxy Antigravity gets, following whichever layout v2rayN currently runs.
pub fn proxy() -> &'static str {
    if v2patch::current_mode() == v2patch::Mode::Gatekeeper { GK_PROXY } else { LEGACY_PROXY }
}
pub fn port_of(proxy: &str) -> &str { proxy.rsplit(':').next().unwrap_or("") }

/// Gatekeeper layout: Antigravity's processes go to the loopback SOCKS hop of the AI line, after the
/// Claude process rule.
pub fn validate_gatekeeper(c: &Value) -> Result<String, String> {
    let routing = c.get("routing").filter(|r| r.is_object()).ok_or("配置缺少 routing 规则节点。")?;
    let mut claude_before = false;
    let mut target = None;
    for r in arr(routing, "rules") {
        if has(r, "process", "Claude") && has(r, "process", "claude") && s(r, "outboundTag") == "proxy" { claude_before = true; }
        if has(r, "process", "Antigravity") { target = Some(r); break; }
    }
    let t = match target { Some(t) if claude_before => t, _ => return Err("Antigravity 进程规则缺失，或不在 Claude 优先规则之后。".into()) };
    let tag = s(t, "outboundTag");
    if !tag.ends_with(&format!("-proxy-{}", v2patch::PROFILE)) { return Err(format!("Antigravity 进程没有分到 Gatekeeper AI 线路（当前出站：{tag}）。")); }
    let out = arr(c, "outbounds").iter().filter(|o| s(o, "tag") == tag).last();
    let ok = out.map(v2patch::is_ai_hop).unwrap_or(false);
    if !ok { return Err(format!("Gatekeeper AI 线路的出站不是 127.0.0.1:{}。", lines::AI_PORT)); }
    Ok("Gatekeeper AI 线路".into())
}

/// Validate whichever layout the config has.
pub fn validate(c: &Value) -> Result<String, String> {
    if v2patch::mode_of(c) == v2patch::Mode::Gatekeeper { validate_gatekeeper(c) } else { validate_config(c) }
}

pub fn launch_allowed(local_ready: bool, stable: bool, confirmed: bool) -> bool { local_ready && (stable || confirmed) }

pub(crate) fn curl(url: &str, post: bool, body: bool) -> procs::Output {
    let mut a: Vec<String> = ["--silent", "--show-error", "--proxy", proxy(), "--noproxy", "localhost.invalid", "--connect-timeout", "6", "--max-time", "9"].iter().map(|x| x.to_string()).collect();
    if post { a.push("--data".into()); a.push(String::new()); }
    if !body { a.extend(["--output", "NUL", "--write-out", "%{http_code}"].iter().map(|x| x.to_string())); }
    a.push(url.into());
    let mut o = procs::run(&paths::curl(), &a, Duration::from_secs(12));
    o.stdout = o.stdout.trim().to_string();
    o
}

pub(crate) fn probe_status(o: &procs::Output) -> String {
    match o.code {
        0 => format!("HTTP {}", o.stdout),
        35 => "TLS 握手中断".into(),
        28 | -1 => "请求超时".into(),
        7 => "无法连接代理或目标".into(),
        56 => "网络接收中断".into(),
        60 => "证书校验失败".into(),
        c => format!("请求失败（curl {c}）"),
    }
}

pub fn audit_script() -> PathBuf { paths::base().join("antigravity-audit.ps1") }

pub fn check_routing() -> Audit {
    let mut a = Audit { bodyguard_mode: "unknown".into(), ..Default::default() };
    let script = audit_script();
    if !script.exists() { a.detail = "缺少 antigravity-audit.ps1 检查脚本".into(); return a; }
    let args: &[&str] = if v2patch::current_mode() == v2patch::Mode::Gatekeeper { &["-Port", "18390", "-Gatekeeper"] } else { &[] };
    let o = procs::run_powershell_file(&script, args, Duration::from_secs(25));
    if o.code != 0 {
        a.detail = if o.stdout == "timeout" { "代理检查脚本超时".into() } else { "代理检查脚本返回异常".into() };
        return a;
    }
    let line = o.stdout.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or("");
    match serde_json::from_str::<Value>(line.trim()) {
        Ok(d) => {
            a.healthy = d.get("healthy").and_then(Value::as_bool).unwrap_or(false);
            a.owned_listener = d.get("ownedListener").and_then(Value::as_bool).unwrap_or(false);
            a.tcp_reachable = d.get("tcpReachable").and_then(Value::as_bool).unwrap_or(a.owned_listener);
            a.detail = s(&d, "detail");
            a.bodyguard_mode = Some(s(&d, "bodyguardMode")).filter(|m| !m.is_empty()).unwrap_or_else(|| "unknown".into());
            a.core_pid = d.get("corePid").and_then(Value::as_u64).unwrap_or(0) as u32;
        }
        Err(_) => a.detail = "无法解析代理状态返回值".into(),
    }
    a
}

struct Attempt { ok: bool, text: String, ms: u64 }

fn probe(url: &str, post: bool, expected: &[&str], rounds: usize) -> Vec<Attempt> {
    (0..rounds).map(|i| {
        if i > 0 { std::thread::sleep(Duration::from_millis(150)); }
        let c = curl(url, post, false);
        Attempt { ok: c.code == 0 && expected.contains(&c.stdout.as_str()), text: probe_status(&c), ms: c.elapsed_ms }
    }).collect()
}

fn summarize(at: &[Attempt]) -> (String, usize) {
    let ok: Vec<&Attempt> = at.iter().filter(|a| a.ok).collect();
    let avg = if ok.is_empty() { 0 } else { ok.iter().map(|a| a.ms).sum::<u64>() / ok.len() as u64 };
    let lat = if avg > 0 { format!(" · 平均 {avg}ms") } else { String::new() };
    let texts: Vec<&str> = at.iter().map(|a| a.text.as_str()).collect();
    (format!("{} / {} 次成功{} · {}", ok.len(), at.len(), lat, texts.join(" / ")), ok.len())
}

pub fn is_sidecar_command(command: &str) -> bool { is_sidecar_command_for(command, &sidecar_loader()) }

fn file_uri_to_path(arg: &str) -> Option<String> {
    let rest = arg.strip_prefix("file:///").or_else(|| arg.strip_prefix("FILE:///"))?;
    let mut bytes = Vec::new();
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&rest[i + 1..i + 3], 16) { bytes.push(v); i += 3; continue; }
        }
        bytes.push(b[i]);
        i += 1;
    }
    Some(String::from_utf8_lossy(&bytes).replace('/', "\\"))
}

pub fn is_sidecar_command_for(command: &str, loader: &Path) -> bool {
    let loader = loader.display().to_string().to_lowercase();
    let mut rest = command;
    while let Some(pos) = rest.find("--import=") {
        let boundary = pos == 0 || rest[..pos].ends_with(char::is_whitespace);
        let after = &rest[pos + 9..];
        let arg = if let Some(q) = after.strip_prefix('"') { q.split('"').next().unwrap_or("") } else { after.split_whitespace().next().unwrap_or("") };
        if boundary {
            if let Some(p) = file_uri_to_path(arg) { if p.to_lowercase() == loader { return true; } }
        }
        rest = after;
    }
    false
}

pub fn app_state() -> AppState {
    let app = app_path().display().to_string();
    let (mut count, mut main_pid, mut proxy_arg) = (0, 0u32, false);
    let want = proxy();
    for p in procs::list().into_iter().filter(|p| p.name.eq_ignore_ascii_case("Antigravity.exe")) {
        let image = procs::image(p.pid).unwrap_or_default();
        let cmd = procs::command_line(p.pid).unwrap_or_default();
        if image.eq_ignore_ascii_case(&app) && is_sidecar_command(&cmd) { continue; }
        count += 1;
        let is_child = cmd.to_lowercase().contains("--type=");
        if !is_child && main_pid == 0 {
            main_pid = p.pid;
            proxy_arg = cmd.to_lowercase().contains(&format!("--proxy-server={want}"));
        }
    }
    let running = count > 0;
    let protected = running && proxy_arg;
    let detail = if !running { "未运行（后台 sidecar 插件已自动忽略）".to_string() }
        else if protected { format!("运行中 · 已携带 {} 专用代理参数 (PID {main_pid})", port_of(want)) }
        else if main_pid > 0 { format!("运行中（PID {main_pid}）· 未检测到 {} 代理参数，建议退出后从 Gatekeeper 启动", port_of(want)) }
        else { "运行中 · 检测到活跃界面进程，请先完全退出后再从 Gatekeeper 启动".to_string() };
    AppState { running, protected, main_pid, detail }
}

pub fn inspect() -> Report {
    let mut r = Report { checked: paths::now_hms(), node: "尚未检查".into(), ip: "尚未检查".into(), ..Default::default() };
    let mut local = true;
    let app = app_path();
    let exists = app.exists();
    r.rows.push(Row::new("程序位置", if exists { "已找到 Antigravity 主程序".into() } else { format!("未找到安装文件：{}", app.display()) }, if exists { State::Ok } else { State::Fail }));
    local &= exists;

    let cfg = resolve_config_path();
    let parsed = paths::read_text(&cfg).ok_or_else(|| "无法读取 v2rayN 配置文件。".to_string())
        .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|_| "配置文件为空或格式无效。".to_string()))
        .and_then(|v| validate(&v));
    let port = port_of(proxy()).to_string();
    match parsed {
        Ok(node) => {
            if port != "7891" {
                let st = lines::status();
                r.node = if st.running { st.ai.node } else { "线路内核未运行".into() };
                r.rows.push(Row::new("专用节点", format!("Gatekeeper AI 线路 · {}（端口 {port}）", r.node), State::Ok));
            } else {
                r.rows.push(Row::new("专用节点", format!("ikuuu · {node}（端口 7891）"), State::Ok));
                r.node = node;
            }
        }
        Err(e) => { local = false; r.node = "配置异常".into(); r.rows.push(Row::new("专用节点", e, State::Fail)); }
    }

    let audit = check_routing();
    r.bodyguard_mode = audit.bodyguard_mode.clone();
    let bg = bodyguard_note(&audit.bodyguard_mode);
    if audit.all_ok() {
        let owner = if port == "7891" { format!("当前 Xray 内核 (PID {})", audit.core_pid) } else { "Gatekeeper 线路内核".into() };
        r.rows.push(Row::new("入口与 Claude 保护", format!("{port} 监听归属{owner}；{bg}"), State::Ok));
    } else {
        let reason = if !audit.healthy { if audit.detail.is_empty() { "Claude 线路配置核验未通过".into() } else { audit.detail.clone() } }
            else if !audit.owned_listener { format!("{port} 端口不归预期的内核监听") }
            else { format!("127.0.0.1:{port} 本地端口暂不可达") };
        r.rows.push(Row::new("入口与 Claude 保护", reason, State::Fail));
        local = false;
    }

    let st = app_state();
    r.app_running = st.running; r.app_protected = st.protected; r.app_pid = st.main_pid; r.app_detail = st.detail.clone();
    let proc_state = if st.running && !st.protected { State::Warn } else { State::Ok };

    if !local {
        for n in ["登录接口", "模型接口", "出口 IP"] { r.rows.push(Row::new(n, "本地校验未通过，跳过联网探测", State::Pending)); }
        r.rows.push(Row::new("Antigravity 进程", st.detail, proc_state));
        r.summary = "本地检查未通过，未发送联网测试".into();
        return r;
    }
    r.local_ready = true;

    // Sequential with pacing: concurrent TLS bursts get dropped on this line.
    let oauth = probe("https://oauth2.googleapis.com/token", true, &["400"], 3);
    std::thread::sleep(Duration::from_millis(150));
    let api = probe("https://daily-cloudcode-pa.googleapis.com/", false, &["404", "200"], 3);
    std::thread::sleep(Duration::from_millis(150));
    let (mut found, mut tries, mut last_err) = (String::new(), 0, String::new());
    for i in 0..3 {
        if i > 0 { std::thread::sleep(Duration::from_millis(150)); }
        tries += 1;
        let o = curl("https://api.ipify.org", false, true);
        if o.code == 0 { if let Ok(ip) = o.stdout.parse::<std::net::IpAddr>() { found = ip.to_string(); break; } }
        last_err = probe_status(&o);
    }
    let (od, ok_o) = summarize(&oauth);
    let (ad, ok_a) = summarize(&api);
    let grade = |n: usize| if n == 3 { State::Ok } else if n > 0 { State::Warn } else { State::Fail };
    r.rows.push(Row::new("登录接口", od, grade(ok_o)));
    r.rows.push(Row::new("模型接口", ad, grade(ok_a)));

    if !found.is_empty() {
        let f = paths::antigravity_dir().join("last-ip.txt");
        let old = paths::read_text(&f).map(|s| s.trim().to_string()).unwrap_or_default();
        let _ = std::fs::write(&f, &found);
        let changed = !old.is_empty() && old != found;
        let retry = if tries > 1 { format!(" · 第 {tries} 次取得") } else { String::new() };
        let desc = format!("{found}{}{retry}", if changed { format!(" · 与上次不同（上次 {old}）") } else { " · 与上次一致（不代表固定 IP）".into() });
        r.rows.push(Row::new("出口 IP", desc, if changed { State::Warn } else { State::Ok }));
        r.ip = found;
    } else {
        r.ip = "未取得".into();
        r.rows.push(Row::new("出口 IP", format!("3 次探测均未取得（{last_err}）"), State::Warn));
    }
    r.rows.push(Row::new("Antigravity 进程", st.detail, proc_state));

    r.ready = ok_o >= 2 && ok_a >= 2;
    r.summary = if ok_o == 3 && ok_a == 3 { "检查通过，可以启动" }
        else if r.ready { "检查通过（存在轻微 TLS 波动）" }
        else if ok_o > 0 || ok_a > 0 { "线路不稳定，可确认后尝试启动" }
        else { "接口连接失败，可确认后尝试启动" }.into();
    r
}

pub fn bodyguard_note(mode: &str) -> &'static str {
    match mode { "protecting" => "Claude 断线保护运行中", "standby" => "Claude 断线保护待命", _ => "Claude 断线保护状态未知" }
}

pub fn launch_command(app: &Path) -> Command { launch_command_with(app, proxy()) }

pub fn launch_command_with(app: &Path, proxy: &str) -> Command {
    let mut c = Command::new(app);
    c.arg(format!("--proxy-server={proxy}"));
    if let Some(d) = app.parent() { c.current_dir(d); }
    for k in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] { c.env(k, proxy); }
    c.env("NO_PROXY", NO_PROXY);
    c.env_remove("ELECTRON_RUN_AS_NODE");
    c
}

pub fn launch() -> Result<u32, String> {
    let app = app_path();
    launch_command(&app).spawn().map(|c| c.id()).map_err(|e| format!("无法启动 Antigravity：{e}"))
}

pub fn save(r: &Report) {
    if let Ok(t) = serde_json::to_string_pretty(r) { let _ = std::fs::write(paths::antigravity_dir().join("last-check.json"), t); }
}

pub fn log(line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(paths::antigravity_dir().join("events.log")) {
        let _ = writeln!(f, "{} {}", paths::now_stamp(), line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "inbounds": [
                {"tag": "socks", "port": 10808, "listen": "127.0.0.1", "protocol": "mixed"},
                {"tag": "socks2", "port": 7891, "listen": "127.0.0.1", "protocol": "mixed"}
            ],
            "routing": {"rules": [
                {"process": ["Claude", "claude"], "outboundTag": "proxy"},
                {"inboundTag": ["socks2"], "domain": ["domain:googleapis.com", "domain:google.com"], "outboundTag": "ikuuu-proxy-HK01"}
            ]},
            "outbounds": [
                {"tag": "proxy", "protocol": "vless"},
                {"tag": "ikuuu-proxy-HK01", "protocol": "shadowsocks"}
            ]
        })
    }

    fn rejected(mutate: impl FnOnce(&mut Value)) -> bool { let mut v = sample(); mutate(&mut v); validate_config(&v).is_err() }

    #[test] fn valid_config_gives_node() { assert_eq!(validate_config(&sample()).unwrap(), "HK01"); }
    #[test] fn public_listener_rejected() { assert!(rejected(|v| v["inbounds"][1]["listen"] = json!("0.0.0.0"))); }
    #[test] fn default_exit_rejected() { assert!(rejected(|v| v["routing"]["rules"][1]["outboundTag"] = json!("proxy"))); }
    #[test] fn duplicate_port_rejected() { assert!(rejected(|v| v["inbounds"].as_array_mut().unwrap().push(json!({"tag":"dup","port":7891,"listen":"127.0.0.1","protocol":"mixed"})))); }
    #[test] fn claude_domain_rejected() { assert!(rejected(|v| v["routing"]["rules"][1]["domain"].as_array_mut().unwrap().push(json!("domain:claude.ai")))); }
    #[test] fn missing_routing_rejected() { assert!(rejected(|v| { v.as_object_mut().unwrap().remove("routing"); })); }
    #[test] fn claude_rule_must_come_first() { assert!(rejected(|v| v["routing"]["rules"].as_array_mut().unwrap().swap(0, 1))); }
    #[test] fn node_must_be_shadowsocks() { assert!(rejected(|v| v["outbounds"][1]["protocol"] = json!("vmess"))); }

    #[test]
    fn real_config_validates_if_present() {
        let p = resolve_config_path();
        if let Some(t) = paths::read_text(&p) {
            let v: Value = serde_json::from_str(&t).unwrap();
            validate_config(&v).expect("installed v2rayN config should pass");
        }
    }

    #[test]
    fn launch_gate() {
        assert!(!launch_allowed(false, true, true), "confirmation cannot override local protection failure");
        assert!(!launch_allowed(true, false, false), "unstable connection requires confirmation");
        assert!(launch_allowed(true, false, true));
        assert!(launch_allowed(true, true, false));
    }

    #[test]
    fn sidecar_detection() {
        let loader = PathBuf::from(r"C:\Users\me\.gemini\antigravity\lib\node_modules\sidecar_sdk\register_loader.js");
        let uri = "file:///C:/Users/me/.gemini/antigravity/lib/node_modules/sidecar_sdk/register_loader.js";
        let app = r#""C:\Users\me\AppData\Local\Programs\antigravity\Antigravity.exe""#;
        assert!(is_sidecar_command_for(&format!("{app} --import={uri} main.mjs"), &loader));
        assert!(is_sidecar_command_for(&format!("{app} --import=\"{uri}\" dist/server.cjs"), &loader));
        assert!(!is_sidecar_command_for(&format!("{app} --proxy-server={LEGACY_PROXY}"), &loader));
        assert!(!is_sidecar_command_for(&format!("{app} --type=renderer"), &loader));
        assert!(!is_sidecar_command_for(&format!("{app} --import=file:///C:/other/register_loader.js main.mjs"), &loader));
        assert!(!is_sidecar_command_for(&format!("{app} x--import={uri}"), &loader));
    }

    #[test]
    fn launch_command_env() {
        let c = launch_command_with(Path::new(r"C:\x\Antigravity.exe"), LEGACY_PROXY);
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, vec![format!("--proxy-server={LEGACY_PROXY}")]);
        let envs: std::collections::HashMap<String, Option<String>> = c.get_envs()
            .map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned()))).collect();
        for k in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] { assert_eq!(envs[k].as_deref(), Some(LEGACY_PROXY)); }
        assert_eq!(envs["NO_PROXY"].as_deref(), Some(NO_PROXY));
        assert_eq!(envs["ELECTRON_RUN_AS_NODE"], None, "GUI must not inherit Node runtime mode");
        assert_eq!(c.get_current_dir(), Some(Path::new(r"C:\x")));
    }

    /// Spawns a real child (cmd.exe) and checks what it actually inherits; parent stays untouched.
    #[test]
    fn child_actually_inherits_proxy() {
        let before = std::env::var("HTTPS_PROXY").ok();
        std::env::set_var("ELECTRON_RUN_AS_NODE", "1");
        // The real launch command pointed at cmd.exe, which tolerates the leading Chromium flag.
        let mut c = launch_command_with(Path::new(r"C:\Windows\System32\cmd.exe"), LEGACY_PROXY);
        c.args(["/c", "echo [%HTTPS_PROXY%][%HTTP_PROXY%][%ALL_PROXY%][%NO_PROXY%][%ELECTRON_RUN_AS_NODE%]"]);
        let out = c.output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains(&format!("[{LEGACY_PROXY}][{LEGACY_PROXY}][{LEGACY_PROXY}][{NO_PROXY}][%ELECTRON_RUN_AS_NODE%]")), "{text}");
        assert_eq!(std::env::var("HTTPS_PROXY").ok(), before);
        std::env::remove_var("ELECTRON_RUN_AS_NODE");
    }

    fn gk_sample() -> Value {
        json!({
            "inbounds": [{"tag": "socks", "port": 7890, "listen": "127.0.0.1", "protocol": "mixed"}],
            "routing": {"rules": [
                {"process": ["Claude", "claude"], "outboundTag": "proxy"},
                {"process": ["Antigravity", "antigravity"], "outboundTag": "9-proxy-Gatekeeper-AI"}
            ]},
            "outbounds": [
                {"tag": "proxy", "protocol": "vless"},
                {"tag": "9-proxy-Gatekeeper-AI", "protocol": "socks", "settings": {"servers": [{"address": "127.0.0.1", "port": 18390}]}}
            ]
        })
    }
    #[test] fn gatekeeper_layout_accepted() { assert!(validate(&gk_sample()).is_ok()); }
    #[test] fn gatekeeper_needs_claude_first() {
        let mut v = gk_sample();
        v["routing"]["rules"].as_array_mut().unwrap().swap(0, 1);
        assert!(validate(&v).is_err());
    }
    #[test] fn gatekeeper_wrong_target_rejected() {
        let mut v = gk_sample();
        v["outbounds"][1]["settings"]["servers"][0]["address"] = json!("10.0.0.5");
        assert!(validate(&v).is_err());
    }
    #[test] fn gatekeeper_flat_outbound_accepted() {
        let mut v = gk_sample();
        v["outbounds"][1]["settings"] = json!({"address": "127.0.0.1", "port": 18390});
        assert!(validate(&v).is_ok());
    }
    #[test] fn port_extracted() { assert_eq!(port_of(GK_PROXY), "18390"); assert_eq!(port_of(LEGACY_PROXY), "7891"); }
}

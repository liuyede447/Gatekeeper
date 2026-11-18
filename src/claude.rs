//! Claude line: drives the PowerShell core (claude-switch.ps1) out of process and reads its state files.
use std::time::Duration;

use serde_json::Value;

use crate::{paths, procs};

pub const CHECK_NAMES: [&str; 14] = ["代理内核", "TUN网卡", "出口IP", "IP一致", "时区", "地区", "IPv6", "DNS", "WebRTC", "保镖", "规则置顶", "客户端语言", "ASN属性", "生态可达性"];

pub fn label(name: &str) -> &'static str {
    match name {
        "代理内核" => "代理服务", "TUN网卡" => "隧道 / 范围", "出口IP" => "出口位置", "IP一致" => "出口稳定性",
        "时区" => "系统时区", "地区" => "国家 / 地区", "IPv6" => "IPv6 旁路", "DNS" => "DNS 接管",
        "WebRTC" => "STUN 出口", "保镖" => "断线保护", "规则置顶" => "Claude 路由", "客户端语言" => "界面语言",
        "ASN属性" => "线路类型", "生态可达性" => "服务连通性", _ => "未知项目",
    }
}

fn default_detail(name: &str) -> Option<&'static str> {
    Some(match name {
        "代理内核" => "当前代理内核正在运行", "TUN网卡" => "隧道已连接", "IP一致" => "与上次检测出口一致",
        "时区" => "与目标时区一致", "地区" => "国家 / 地区符合预期", "规则置顶" => "Claude 域名规则已配置",
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Code { Ok, Warn, Fail, Pending }

#[derive(Clone, Debug)]
pub struct CheckRow { pub name: &'static str, pub code: Code, pub detail: String }

fn row(name: &'static str, code: Code, detail: &str) -> CheckRow {
    let mut d = detail.trim().to_string();
    if d.is_empty() && code == Code::Ok { d = default_detail(name).unwrap_or("").into(); }
    if d.is_empty() {
        d = match code { Code::Pending => "正在检查…", Code::Fail => "未通过，详情见检查记录", _ => "检查通过" }.into();
    }
    CheckRow { name, code, detail: d }
}

pub fn pending_rows() -> Vec<CheckRow> { CHECK_NAMES.iter().map(|n| row(n, Code::Pending, "")).collect() }

#[derive(Clone, Debug, Default)]
pub struct CheckResult {
    pub rows: Vec<CheckRow>,
    pub returned: usize,
    pub duplicates: bool,
    pub proxy: Option<String>,
    pub protection_info: Option<String>,
}

impl CheckResult {
    pub fn count(&self, c: Code) -> usize { self.rows.iter().filter(|r| r.code == c).count() }
    /// Launch is allowed only when all 14 rows came back exactly once and none failed.
    pub fn passed(&self) -> bool { self.count(Code::Fail) == 0 && self.returned == CHECK_NAMES.len() && !self.duplicates }
    pub fn complete(&self) -> bool { self.returned == CHECK_NAMES.len() && !self.duplicates }
}

/// Parses `名称=ok|warn|fail:详情` lines. Missing rows count as failures.
pub fn parse_check(output: &str) -> CheckResult {
    let mut found: Vec<Option<CheckRow>> = vec![None; CHECK_NAMES.len()];
    let mut res = CheckResult::default();
    for raw in output.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        let Some((name, rest)) = line.split_once('=') else { continue };
        let name = name.trim();
        if name == "protection-info" { res.protection_info = Some(rest.trim().to_string()); continue; }
        let Some(idx) = CHECK_NAMES.iter().position(|n| *n == name) else { continue };
        let (code, detail) = match rest.split_once(':') { Some((c, d)) => (c.trim(), d), None => (rest.trim(), "") };
        let (code, detail) = match code.to_ascii_lowercase().as_str() {
            "ok" => (Code::Ok, detail), "warn" => (Code::Warn, detail), "fail" => (Code::Fail, detail),
            _ => (Code::Fail, "无法识别检测结果"),
        };
        if idx == 0 && code == Code::Ok { res.proxy = Some(detail.trim().to_string()); }
        if found[idx].is_some() { res.duplicates = true; }
        found[idx] = Some(row(CHECK_NAMES[idx], code, detail));
    }
    res.returned = found.iter().filter(|f| f.is_some()).count();
    let ordered: Vec<CheckRow> = found.into_iter().enumerate()
        .map(|(i, f)| f.unwrap_or_else(|| row(CHECK_NAMES[i], Code::Fail, "没有收到这一项的结果，请重新检查"))).collect();
    // Failures first, then warnings, then passes; original order kept inside each group.
    for c in [Code::Fail, Code::Warn, Code::Ok] { res.rows.extend(ordered.iter().filter(|r| r.code == c).cloned()); }
    res
}

/// Core output uses OK:/FAIL:/NOTE:/INFO:/FIX: prefixes; never show them.
pub fn clean_message(text: &str) -> String {
    text.lines().map(|l| {
        let t = l.trim();
        for p in ["OK:", "FAIL:", "NOTE:", "INFO:", "FIX:"] { if let Some(r) = t.strip_prefix(p) { return r.trim().to_string(); } }
        t.to_string()
    }).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

pub fn run_core(action: &str, account: Option<&str>) -> procs::Output {
    let script = paths::base().join("claude-switch.ps1");
    let mut extra = vec![action];
    if let Some(a) = account { extra.push(a); }
    // Switching copies a whole profile; give it room.
    let timeout = if matches!(action, "switch" | "launch-desktop") { 900 } else { 300 };
    procs::run_powershell_file(&script, &extra, Duration::from_secs(timeout))
}

// ---------- local state (cheap, polled every few seconds) ----------

#[derive(Clone, Debug, Default)]
pub struct Desktop { pub running: bool, pub unknown: bool }

fn legacy_executables() -> Vec<String> {
    let l = paths::local_appdata();
    vec![l.join(r"AnthropicClaude\Claude.exe").display().to_string(), l.join(r"Programs\Claude\Claude.exe").display().to_string()]
}

/// `...\WindowsApps\Claude_<a.b.c.d>_<arch>__<publisher>\app\claude.exe`
pub fn is_store_claude_image(image: &str) -> bool {
    let lower = image.to_lowercase();
    let Some(pos) = lower.find("\\windowsapps\\claude_") else { return false };
    let rest = &lower[pos + "\\windowsapps\\claude_".len()..];
    let Some((pkg, tail)) = rest.split_once('\\') else { return false };
    if tail != "app\\claude.exe" { return false; }
    let mut parts = pkg.splitn(2, '_');
    let version = parts.next().unwrap_or("");
    let identity = parts.next().unwrap_or("");
    let v: Vec<&str> = version.split('.').collect();
    v.len() == 4 && v.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) && identity.ends_with("__pzs8sxrjxfjjc")
}

/// Claude Desktop only. The Claude Code CLI is also named claude.exe and must not count.
pub fn desktop_state() -> Desktop {
    let legacy = legacy_executables();
    let mut d = Desktop::default();
    for p in procs::list().into_iter().filter(|p| p.name.eq_ignore_ascii_case("claude.exe")) {
        match procs::image(p.pid) {
            Some(img) if is_store_claude_image(&img) || legacy.iter().any(|l| l.eq_ignore_ascii_case(&img)) => { d.running = true; break; }
            Some(_) => {}
            None => d.unknown = true,
        }
    }
    if d.running { d.unknown = false; }
    d
}

#[derive(Clone, Debug, Default)]
pub struct AccountUi { pub desktop_only: bool, pub name_a: Option<String>, pub name_b: Option<String> }

pub fn read_account_ui() -> AccountUi {
    let v = paths::read_json(&paths::base().join("accounts-ui.json")).unwrap_or(Value::Null);
    let name = |id: &str| v.get("names").and_then(|n| n.get(id)).and_then(Value::as_str).map(sanitize_name).filter(|s| !s.is_empty());
    AccountUi { desktop_only: v.get("desktopOnly").and_then(Value::as_bool).unwrap_or(false), name_a: name("A"), name_b: name("B") }
}

fn write_account_ui(mutate: impl FnOnce(&mut serde_json::Map<String, Value>)) -> std::io::Result<()> {
    let p = paths::base().join("accounts-ui.json");
    let mut v = paths::read_json(&p).filter(Value::is_object).unwrap_or_else(|| Value::Object(Default::default()));
    mutate(v.as_object_mut().unwrap());
    paths::write_atomic(&p, &serde_json::to_string_pretty(&v).unwrap())
}

pub fn set_desktop_only(on: bool) -> std::io::Result<()> { write_account_ui(|m| { m.insert("desktopOnly".into(), Value::Bool(on)); }) }

pub fn rename(id: &str, raw: &str) -> Result<String, String> {
    if id != "A" && id != "B" { return Err("账号槽位无效".into()); }
    let name = sanitize_name(raw);
    if name.is_empty() { return Err("名称无效，没有修改。".into()); }
    write_account_ui(|m| {
        let names = m.entry("names").or_insert_with(|| Value::Object(Default::default()));
        if !names.is_object() { *names = Value::Object(Default::default()); }
        names.as_object_mut().unwrap().insert(id.into(), Value::String(name.clone()));
    }).map_err(|e| e.to_string())?;
    Ok(name)
}

/// Display label only: drop control / zero-width / bidi characters, collapse spaces, max 16 chars.
pub fn sanitize_name(s: &str) -> String {
    let bad = |c: char| c.is_control() || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let cleaned: String = s.chars().filter(|c| !bad(*c)).collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(16).collect::<String>().trim().to_string()
}

pub fn current_account() -> &'static str {
    match paths::read_text(&paths::base().join("current.txt")).map(|s| s.trim().to_string()).as_deref() {
        Some("A") => "A", Some("B") => "B", _ => "none",
    }
}

pub fn snapshot_time(id: &str) -> Option<String> {
    let m = std::fs::metadata(paths::base().join("accounts").join(id)).ok()?.modified().ok()?;
    Some(format_filetime(m))
}

fn format_filetime(t: std::time::SystemTime) -> String {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let d = t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let ticks = d.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut local: SYSTEMTIME = std::mem::zeroed();
        FileTimeToSystemTime(&ft, &mut utc);
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local);
        format!("{}月{}日 {:02}:{:02}", local.wMonth, local.wDay, local.wHour, local.wMinute)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Guard { pub ready: bool, pub paused: bool, pub mode: String, pub managed: u64 }

pub fn guard_state() -> Guard {
    let base = paths::base();
    let paused = paths::read_json(&base.join("guard-policy.json")).and_then(|v| v.get("mode").and_then(Value::as_str).map(|m| m == "paused")).unwrap_or(false);
    let fresh = std::fs::metadata(base.join("bodyguard-heartbeat.txt")).ok().and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok()).map(|e| e.as_secs() < 30).unwrap_or(false);
    let status = paths::read_json(&base.join("bodyguard-status.json")).unwrap_or(Value::Null);
    Guard {
        ready: !paused && fresh,
        paused,
        mode: status.get("mode").and_then(Value::as_str).unwrap_or("unknown").to_string(),
        managed: status.get("managedProcesses").and_then(Value::as_u64).unwrap_or(0),
    }
}

pub fn deferred() -> bool { paths::base().join("activation-deferred.txt").exists() }

pub fn proxy_provider() -> String {
    paths::read_json(&paths::base().join("proxy-settings.json")).and_then(|v| v.get("provider").and_then(Value::as_str).map(String::from)).unwrap_or_else(|| "auto".into())
}

pub fn set_proxy_provider(provider: &str) -> std::io::Result<()> {
    let p = paths::base().join("proxy-settings.json");
    let mut v = paths::read_json(&p).filter(Value::is_object).unwrap_or_else(|| serde_json::json!({"v2rayNRoot": ""}));
    v.as_object_mut().unwrap().insert("provider".into(), Value::String(provider.into()));
    paths::write_atomic(&p, &serde_json::to_string_pretty(&v).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(code_for: impl Fn(&str) -> &'static str) -> String {
        CHECK_NAMES.iter().map(|n| format!("{n}={}:细节", code_for(n))).collect::<Vec<_>>().join("\r\n")
    }

    #[test]
    fn all_ok_passes() {
        let r = parse_check(&format!("\u{feff}{}\nprotection-info=防直连已启用", full(|_| "ok")));
        assert!(r.passed());
        assert_eq!(r.protection_info.as_deref(), Some("防直连已启用"));
        assert_eq!(r.proxy.as_deref(), Some("细节"));
    }

    #[test]
    fn missing_row_blocks() {
        let text = full(|_| "ok").lines().skip(1).collect::<Vec<_>>().join("\n");
        let r = parse_check(&text);
        assert!(!r.passed());
        assert_eq!(r.count(Code::Fail), 1);
    }

    #[test]
    fn duplicate_blocks() {
        let r = parse_check(&format!("{}\n时区=ok:again", full(|_| "ok")));
        assert!(r.duplicates && !r.passed());
    }

    #[test]
    fn warn_allows_fail_blocks_and_sorts() {
        let r = parse_check(&full(|n| if n == "IPv6" { "warn" } else { "ok" }));
        assert!(r.passed());
        let r = parse_check(&full(|n| if n == "DNS" { "fail" } else if n == "IPv6" { "warn" } else { "ok" }));
        assert!(!r.passed());
        assert_eq!(r.rows[0].name, "DNS");
        assert_eq!(r.rows[1].name, "IPv6");
    }

    #[test]
    fn unknown_code_is_failure() {
        let r = parse_check(&full(|n| if n == "DNS" { "maybe" } else { "ok" }));
        assert!(!r.passed());
    }

    #[test]
    fn messages_are_cleaned() {
        assert_eq!(clean_message("OK:已启动\nNOTE: 注意\n\n"), "已启动 注意");
    }

    #[test]
    fn names_sanitized() {
        assert_eq!(sanitize_name("  工作\u{200b}  账号 "), "工作 账号");
        assert_eq!(sanitize_name("12345678901234567890").chars().count(), 16);
        assert_eq!(sanitize_name("\u{202e}\u{feff}"), "");
    }

    #[test]
    fn store_image_pattern() {
        assert!(is_store_claude_image(r"E:\WindowsApps\Claude_5.11492.5.0_x64__pzs8sxrjxfjjc\app\claude.exe"));
        assert!(is_store_claude_image(r"C:\Program Files\WindowsApps\Claude_1.0.0.0_arm64__pzs8sxrjxfjjc\app\Claude.exe"));
        assert!(!is_store_claude_image(r"C:\Users\me\.local\bin\claude.exe"));
        assert!(!is_store_claude_image(r"E:\WindowsApps\Claude_5.1_x64__pzs8sxrjxfjjc\app\claude.exe"));
        assert!(!is_store_claude_image(r"E:\WindowsApps\Claude_5.11492.5.0_x64__other\app\claude.exe"));
        assert!(!is_store_claude_image(r"E:\WindowsApps\Claude_5.11492.5.0_x64__pzs8sxrjxfjjc\app\resources\claude.exe"));
    }
}

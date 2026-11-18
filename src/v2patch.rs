//! One-time switch of v2rayN from the old ikuuu split (three rules to one Shadowsocks node plus the
//! 7891 entry) to the Gatekeeper AI line (two rules to a loopback SOCKS hop at 127.0.0.1:18390).
//!
//! Gatekeeper never starts, stops or elevates v2rayN: the user runs their client the way they like.
//! The switch only edits v2rayN's database (after a backup); it takes effect the next time the user
//! restarts the service in v2rayN. Gatekeeper then sees the new config and runs the same Claude
//! protection audit the bodyguard uses. Undo writes the old rules back the same way.
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use crate::{lines, paths, procs};

pub const PROFILE: &str = "Gatekeeper-AI";
pub const ROOT: &str = r"D:\v2rayN-windows-64";

/// Must match `Get-GatekeeperAiDomains` in proxy-runtime.ps1 exactly; the audit compares the list.
pub const DOMAINS: [&str; 17] = [
    "domain:gemini.google.com",
    "domain:google.com",
    "domain:googleapis.com",
    "domain:gstatic.com",
    "domain:googleusercontent.com",
    "domain:ggpht.com",
    "domain:recaptcha.net",
    "domain:google.dev",
    "domain:antigravity.google",
    "domain:gvt1.com",
    "domain:gvt2.com",
    "domain:googletagmanager.com",
    "domain:google-analytics.com",
    "domain:doubleclick.net",
    "domain:googlesyndication.com",
    "domain:googleadservices.com",
    "domain:withgoogle.com"
];
const PROCESS_RULE: &str = "GoogleAI-process";
const DOMAIN_RULE: &str = "GoogleAI-domain";
const ENTRY_RULE: &str = "GoogleAI-dedicated-entry";

/// v2rayN folder: `v2rayNRoot` in proxy-settings.json, else the default.
pub fn root() -> PathBuf {
    crate::antigravity::resolve_config_path().parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(ROOT))
}
fn db() -> PathBuf { root().join(r"guiConfigs\guiNDB.db") }
fn gui_config() -> PathBuf { root().join(r"guiConfigs\guiNConfig.json") }
fn core_config() -> PathBuf { root().join(r"binConfigs\config.json") }
pub fn backups() -> PathBuf { paths::data().join("backups") }

/// Address and port of a SOCKS outbound. v2rayN 7.x writes Xray's flat form
/// (`settings.address/port`); older builds use `settings.servers[0]`. Accept both.
pub fn socks_target(o: &Value) -> Option<(String, String)> {
    if o.get("protocol").and_then(Value::as_str) != Some("socks") { return None; }
    let st = o.get("settings")?;
    let srv = st.get("servers").and_then(Value::as_array).and_then(|a| a.first()).unwrap_or(st);
    let addr = srv.get("address").and_then(Value::as_str)?.to_string();
    let port = match srv.get("port")? { Value::Number(n) => n.to_string(), Value::String(x) => x.clone(), _ => return None };
    Some((addr, port))
}

/// True when the outbound is the loopback hop to Gatekeeper's AI line.
pub fn is_ai_hop(o: &Value) -> bool {
    socks_target(o) == Some(("127.0.0.1".into(), lines::AI_PORT.to_string()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode { Legacy, Gatekeeper, Unknown }

/// Which topology the running v2rayN config has.
pub fn mode_of(c: &Value) -> Mode {
    let outs = c.get("outbounds").and_then(Value::as_array).cloned().unwrap_or_default();
    if outs.iter().any(|o| o.get("tag").and_then(Value::as_str).map(|t| t.ends_with(&format!("-proxy-{PROFILE}"))).unwrap_or(false)) {
        return Mode::Gatekeeper;
    }
    let ins = c.get("inbounds").and_then(Value::as_array).cloned().unwrap_or_default();
    if ins.iter().any(|i| i.get("tag").and_then(Value::as_str) == Some("socks2")) { Mode::Legacy } else { Mode::Unknown }
}

pub fn current_mode() -> Mode {
    paths::read_json(&crate::antigravity::resolve_config_path()).map(|c| mode_of(&c)).unwrap_or(Mode::Unknown)
}

/// What still blocks the switch. Empty = ready.
pub fn blockers() -> Vec<String> {
    let mut b = Vec::new();
    if !lines::port_open(lines::AI_PORT) { b.push("先启动 Gatekeeper 线路内核".into()); }
    if current_mode() == Mode::Gatekeeper { b.push("已经切换过了".into()); }
    else if db_patched() { b.push("已写入，等待 v2rayN 重启服务".into()); }
    b
}

/// The database already carries the new rules (they may not be active until v2rayN restarts).
pub fn db_patched() -> bool {
    let Ok(c) = rusqlite::Connection::open_with_flags(db(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else { return false };
    let rs: String = c.query_row("select RuleSet from RoutingItem where IsActive=1", [], |r| r.get(0)).unwrap_or_default();
    let rules: Vec<Value> = serde_json::from_str(&rs).unwrap_or_default();
    rules.iter().any(|r| r.get("Id").and_then(Value::as_str) == Some(DOMAIN_RULE) && r.get("OutboundTag").and_then(Value::as_str) == Some(PROFILE))
}

/// Rewrites the active routing's rule list. Pure; unit-tested.
pub fn patch_rules(rules: &mut Vec<Value>) -> Result<(), String> {
    let pos = |rules: &Vec<Value>, id: &str| rules.iter().position(|r| r.get("Id").and_then(Value::as_str) == Some(id));
    let (Some(p), Some(d)) = (pos(rules, PROCESS_RULE), pos(rules, DOMAIN_RULE)) else {
        return Err("v2rayN 路由里找不到原来的 Antigravity / Gemini 规则，未做任何修改".into());
    };
    if p != 1 || d != 2 { return Err("原 ikuuu 规则不在 Claude 进程规则之后，未做任何修改".into()); }
    let claude_first = rules[0].get("Process").and_then(Value::as_array).map(|a| a.iter().any(|x| x == "Claude")).unwrap_or(false)
        && rules[0].get("OutboundTag").and_then(Value::as_str) == Some("proxy");
    if !claude_first { return Err("第一条规则不是 Claude 进程规则，未做任何修改".into()); }
    rules[p]["OutboundTag"] = json!(PROFILE);
    rules[p]["Remarks"] = json!("Antigravity via Gatekeeper AI line");
    rules[d]["OutboundTag"] = json!(PROFILE);
    rules[d]["Domain"] = json!(DOMAINS);
    rules[d]["Remarks"] = json!("Google family via Gatekeeper AI line (one exit for login, reCAPTCHA and Gemini)");
    rules.retain(|r| r.get("Id").and_then(Value::as_str) != Some(ENTRY_RULE));
    Ok(())
}

fn backup() -> Result<PathBuf, String> {
    let dir = backups().join(format!("v2rayN-{}", paths::now_stamp().replace([':', ' ', '-'], "")));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // SQLite's own backup, so a database v2rayN has open is copied consistently.
    let src = rusqlite::Connection::open_with_flags(db(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| format!("打不开 v2rayN 数据库：{e}"))?;
    src.backup(rusqlite::MAIN_DB, dir.join("guiNDB.db"), None).map_err(|e| format!("备份数据库失败：{e}"))?;
    for f in [gui_config(), core_config()] {
        std::fs::copy(&f, dir.join(f.file_name().unwrap())).map_err(|e| format!("备份 {} 失败：{e}", f.display()))?;
    }
    Ok(dir)
}

pub fn latest_backup() -> Option<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(backups()).ok()?.flatten().map(|e| e.path())
        .filter(|p| p.file_name().map(|n| n.to_string_lossy().starts_with("v2rayN-")).unwrap_or(false) && p.join("guiNDB.db").exists()).collect();
    v.sort();
    v.pop()
}

fn edit_db() -> Result<(), String> { edit_db_at(&db()) }

/// `--v2rayn-dryrun <copy of guiNDB.db>`: apply the edit to a copy and describe the result.
pub fn dry_run(path: &Path) -> Result<String, String> {
    edit_db_at(path)?;
    let c = rusqlite::Connection::open(path).map_err(|e| e.to_string())?;
    let row: (String, i64, String, String, i64, String, i64) = c.query_row(
        "select IndexId, ConfigType, Subid, Address, Port, Remarks, IsSub from ProfileItem where Remarks=?1", [PROFILE],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))).map_err(|e| e.to_string())?;
    let rs: String = c.query_row("select RuleSet from RoutingItem where IsActive=1", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let rules: Vec<Value> = serde_json::from_str(&rs).map_err(|e| e.to_string())?;
    let mut out = format!("profile: id={} type={} subid='{}' addr={} port={} remarks={} isSub={}\n", row.0, row.1, row.2, row.3, row.4, row.5, row.6);
    for (i, r) in rules.iter().enumerate().take(5) {
        out.push_str(&format!("rule {i}: {} -> {} domains={} inbound={}\n", r["Id"], r["OutboundTag"], r["Domain"].as_array().map(|a| a.len()).unwrap_or(0), r["InboundTag"]));
    }
    out.push_str(&format!("rules total {}", rules.len()));
    Ok(out)
}

fn edit_db_at(path: &Path) -> Result<(), String> {
    let mut c = rusqlite::Connection::open(path).map_err(|e| format!("打不开 v2rayN 数据库：{e}"))?;
    c.busy_timeout(Duration::from_secs(5)).ok();
    let tx = c.transaction().map_err(|e| e.to_string())?;
    let existing: Option<String> = tx.query_row("select IndexId from ProfileItem where Remarks=?1", [PROFILE], |r| r.get(0)).ok();
    match existing {
        Some(id) => {
            tx.execute("update ProfileItem set ConfigType=4, Address='127.0.0.1', Port=?1, Subid='', IsSub=0, Password='', Username='' where IndexId=?2",
                rusqlite::params![lines::AI_PORT as i64, id]).map_err(|e| e.to_string())?;
        }
        None => {
            // Numeric ids like v2rayN's own; empty Subid so subscription updates never delete it.
            let id = format!("{}", 4_000_000_000_000_000_000u64 + u64::from_str_radix(&lines::random_hex(15), 16).unwrap_or(1) % 1_000_000_000_000_000_000);
            tx.execute("insert into ProfileItem (IndexId, ConfigType, ConfigVersion, Subid, IsSub, DisplayLog, Remarks, Address, Port, Password, Username, Network, StreamSecurity, AllowInsecure, Alpn, AlterId)
                        values (?1, 4, 4, '', 0, 1, ?2, '127.0.0.1', ?3, '', '', '', '', '', '', 0)",
                rusqlite::params![id, PROFILE, lines::AI_PORT as i64]).map_err(|e| e.to_string())?;
        }
    }
    let (rid, rs): (String, String) = tx.query_row("select Id, RuleSet from RoutingItem where IsActive=1", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|_| "找不到当前启用的 v2rayN 路由".to_string())?;
    let mut rules: Vec<Value> = serde_json::from_str(&rs).map_err(|_| "v2rayN 路由格式无法识别".to_string())?;
    patch_rules(&mut rules)?;
    tx.execute("update RoutingItem set RuleSet=?1 where Id=?2", rusqlite::params![serde_json::to_string(&rules).unwrap(), rid]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// Claude protection audit, exactly as the bodyguard runs it. `$BASE` must be set: the settings
/// loader reads proxy-settings.json through it, and without it every check falls back to defaults.
pub fn protection_healthy() -> (bool, String) {
    let script = "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); $BASE=Join-Path $env:USERPROFILE '.gatekeeper'; . (Join-Path $BASE 'proxy-runtime.ps1'); . (Join-Path $BASE 'direct-guard.ps1'); $s=Get-SwitcherProxyState 'v2rayN'; @{healthy=[bool]$s.healthy; detail=[string]$s.detail} | ConvertTo-Json -Compress";
    let o = procs::run(&paths::powershell(), &["-NoProfile".into(), "-ExecutionPolicy".into(), "Bypass".into(), "-Command".into(), script.into()], Duration::from_secs(60));
    let v: Value = o.stdout.lines().rev().find(|l| l.trim_start().starts_with('{')).and_then(|l| serde_json::from_str(l).ok()).unwrap_or(Value::Null);
    (v["healthy"].as_bool().unwrap_or(false), v["detail"].as_str().unwrap_or("保护核验没有返回结果").to_string())
}

/// The bodyguard loads proxy-runtime.ps1 once at start. If the script is newer than the running
/// bodyguard, restart it, but only when that is harmless: Claude is closed, or the fresh audit
/// (which the new bodyguard will run) passes on the current core.
pub fn refresh_bodyguard() -> Option<String> {
    let script = paths::base().join("proxy-runtime.ps1");
    let changed = std::fs::metadata(&script).and_then(|m| m.modified()).ok()?;
    let ps = "Get-CimInstance Win32_Process -Filter \"Name='powershell.exe'\" | Where-Object { $_.CommandLine -match 'claude-bodyguard\\.ps1' } | ForEach-Object { ([datetime]$_.CreationDate).ToUniversalTime().ToString('o') } | Select-Object -First 1";
    let o = procs::run(&paths::powershell(), &["-NoProfile".into(), "-Command".into(), ps.into()], Duration::from_secs(20));
    let started = o.stdout.trim();
    let changed_utc = chrono_like(changed);
    if !started.is_empty() && started > changed_utc.as_str() { return None; }
    if crate::claude::desktop_state().running && !protection_healthy().0 { return Some("保镖的核验规则待更新：Claude 退出后会自动完成".into()); }
    for a in [["/End", "/TN", "ClaudeBodyguard"], ["/Run", "/TN", "ClaudeBodyguard"]] {
        let args: Vec<String> = a.iter().map(|x| x.to_string()).collect();
        let _ = procs::run(Path::new(r"C:\Windows\System32\schtasks.exe"), &args, Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(600));
    }
    Some("保镖已重新载入核验规则".into())
}

/// SystemTime as an ISO-8601 UTC string comparable with PowerShell's 'o' format.
fn chrono_like(t: std::time::SystemTime) -> String {
    let secs = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Civil-from-days (Howard Hinnant).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Write the new rules into v2rayN's database. Takes effect when the user restarts the service.
pub fn apply(step: &dyn Fn(&str)) -> Result<String, String> {
    let b = blockers();
    if !b.is_empty() { return Err(format!("还不能切换：{}", b.join("；"))); }
    step("备份 v2rayN 数据库与配置…");
    let dir = backup()?;
    step("写入新路由：Google 全家与 Antigravity → Gatekeeper AI 线路…");
    edit_db()?;
    step("更新 Claude 保镖的核验规则…");
    if let Some(m) = refresh_bodyguard() { step(&m); }
    Ok(format!("已写入 v2rayN（备份在 {}）。下一步：退出 Claude，在 v2rayN 里点“重启服务”（或像平时一样重开 v2rayN），再从 Gatekeeper 启动 Claude。", dir.display()))
}

/// Put the old rules back from the newest backup, in place (v2rayN may be running).
pub fn rollback() -> Result<String, String> {
    let dir = latest_backup().ok_or("没有找到 v2rayN 备份")?;
    let old = rusqlite::Connection::open_with_flags(dir.join("guiNDB.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
    let (rid, rs): (String, String) = old.query_row("select Id, RuleSet from RoutingItem where IsActive=1", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
    let mut c = rusqlite::Connection::open(db()).map_err(|e| format!("打不开 v2rayN 数据库：{e}"))?;
    c.busy_timeout(Duration::from_secs(5)).ok();
    let tx = c.transaction().map_err(|e| e.to_string())?;
    tx.execute("update RoutingItem set RuleSet=?1 where Id=?2", rusqlite::params![rs, rid]).map_err(|e| e.to_string())?;
    tx.execute("delete from ProfileItem where Remarks=?1", [PROFILE]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok("已写回旧路由。在 v2rayN 里点“重启服务”后生效（重启前先退出 Claude）。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy() -> Vec<Value> {
        vec![
            json!({"Id": "ClaudeSwitcherNativeTun-0", "Process": ["Claude", "claude"], "OutboundTag": "proxy"}),
            json!({"Id": PROCESS_RULE, "Process": ["Antigravity"], "OutboundTag": "日本S01 | IEPL"}),
            json!({"Id": DOMAIN_RULE, "Domain": ["domain:gemini.google.com"], "OutboundTag": "日本S01 | IEPL"}),
            json!({"Id": ENTRY_RULE, "InboundTag": ["socks2"], "Domain": ["domain:google.com"], "OutboundTag": "日本S01 | IEPL"}),
            json!({"Id": "ClaudeSwitcherNativeTun-1", "Domain": ["domain:claude.ai"], "OutboundTag": "proxy"}),
        ]
    }
    #[test] fn patch_moves_rules_and_drops_entry() {
        let mut r = legacy();
        patch_rules(&mut r).unwrap();
        assert_eq!(r.len(), 4);
        assert_eq!(r[1]["OutboundTag"], PROFILE);
        assert_eq!(r[2]["OutboundTag"], PROFILE);
        assert_eq!(r[2]["Domain"], json!(DOMAINS));
        assert_eq!(r[3]["Id"], "ClaudeSwitcherNativeTun-1");
        assert_eq!(r[0]["OutboundTag"], "proxy");
    }
    #[test] fn refuses_when_order_changed() {
        let mut r = legacy();
        r.swap(0, 1);
        assert!(patch_rules(&mut r).is_err());
    }
    #[test] fn refuses_without_old_rules() {
        let mut r = vec![legacy()[0].clone()];
        assert!(patch_rules(&mut r).is_err());
    }
    #[test] fn socks_shapes() {
        assert!(is_ai_hop(&json!({"protocol": "socks", "settings": {"address": "127.0.0.1", "port": 18390}})));
        assert!(is_ai_hop(&json!({"protocol": "socks", "settings": {"servers": [{"address": "127.0.0.1", "port": 18390}]}})));
        assert!(!is_ai_hop(&json!({"protocol": "socks", "settings": {"address": "127.0.0.1", "port": 7890}})));
        assert!(!is_ai_hop(&json!({"protocol": "http", "settings": {"address": "127.0.0.1", "port": 18390}})));
    }
    #[test] fn modes() {
        assert_eq!(mode_of(&json!({"inbounds": [{"tag": "socks2"}], "outbounds": []})), Mode::Legacy);
        assert_eq!(mode_of(&json!({"inbounds": [], "outbounds": [{"tag": "1-proxy-Gatekeeper-AI"}]})), Mode::Gatekeeper);
        assert_eq!(mode_of(&json!({})), Mode::Unknown);
    }
    #[test] fn domains_match_bodyguard_audit() {
        // The repository engine copy, and the installed one when present, must list exactly the same
        // domains in the same order.
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(r"engine\proxy-runtime.ps1");
        let installed = paths::home().join(r".gatekeeper\proxy-runtime.ps1");
        let repo_text = paths::read_text(&repo).expect("engine/proxy-runtime.ps1 missing");
        for text in std::iter::once(repo_text).chain(paths::read_text(&installed)) {
            let line = text.lines().skip_while(|l| !l.contains("function Get-GatekeeperAiDomains")).nth(1).unwrap_or("");
            let listed: Vec<&str> = line.split('\'').filter(|x| x.starts_with("domain:")).collect();
            assert_eq!(listed, DOMAINS.to_vec());
        }
    }
    #[test] fn domains_cover_google_signin_and_captcha() {
        for d in ["domain:google.com", "domain:gstatic.com", "domain:recaptcha.net", "domain:gemini.google.com"] { assert!(DOMAINS.contains(&d)); }
        assert!(!DOMAINS.iter().any(|d| d.contains("claude") || d.contains("anthropic")));
    }
}

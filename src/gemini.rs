//! Gemini line. Gemini only sends messages when Google sees the whole session (sign-in, reCAPTCHA,
//! attestation and the chat request) from one supported country. So the check is about the exit:
//! is gemini.google.com routed for every app, does the rest of Google share that route, and where
//! does that route come out.
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::antigravity::{self as ag, arr, has, s, Row, State};
use crate::{lines, paths, procs, v2patch};

pub const URL: &str = "https://gemini.google.com/app";
const DOMAIN: &str = "domain:gemini.google.com";
/// Google services Gemini's page talks to besides gemini.google.com itself.
const COMPANIONS: [&str; 3] = ["domain:google.com", "domain:gstatic.com", "domain:googleapis.com"];

/// Regions where Gemini is not offered (ISO 3166 alpha-2).
const UNSUPPORTED: [&str; 10] = ["CN", "HK", "MO", "RU", "BY", "IR", "KP", "CU", "SY", "VE"];

pub fn region_supported(cc: &str) -> bool {
    let cc = cc.trim().to_ascii_uppercase();
    cc.len() == 2 && !UNSUPPORTED.contains(&cc.as_str())
}

pub fn region_name(cc: &str) -> String {
    let n = match cc.trim().to_ascii_uppercase().as_str() {
        "JP" => "日本", "US" => "美国", "SG" => "新加坡", "TW" => "台湾", "KR" => "韩国", "GB" => "英国",
        "DE" => "德国", "FR" => "法国", "CA" => "加拿大", "AU" => "澳大利亚", "IN" => "印度", "HK" => "香港",
        "CN" => "中国大陆", "MO" => "澳门", "RU" => "俄罗斯", "TR" => "土耳其", "AR" => "阿根廷", "UA" => "乌克兰",
        _ => return cc.trim().to_ascii_uppercase(),
    };
    format!("{n}（{}）", cc.trim().to_ascii_uppercase())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
pub enum Topology { Gatekeeper, Legacy }

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub topology: Topology,
    /// Node name for the old layout; empty for the Gatekeeper line (ask the line core).
    pub node: String,
    /// Sign-in, reCAPTCHA and static assets share Gemini's route.
    pub same_exit: bool,
}

/// The first rule that mentions gemini.google.com decides where Gemini goes.
pub fn validate_rule(c: &Value) -> Result<Route, String> {
    let routing = c.get("routing").filter(|r| r.is_object()).ok_or("配置缺少 routing 规则节点。")?;
    let rule = arr(routing, "rules").iter().find(|r| has(r, "domain", DOMAIN))
        .ok_or("没有找到 gemini.google.com 的分流规则，Gemini 会走默认代理。")?;
    if !arr(rule, "inboundTag").is_empty() {
        return Err("gemini.google.com 的规则只对部分入口生效，浏览器访问不会走专用线路。".into());
    }
    let tag = s(rule, "outboundTag");
    let out = arr(c, "outbounds").iter().filter(|o| s(o, "tag") == tag).last();
    let same_exit = COMPANIONS.iter().all(|d| has(rule, "domain", d));
    if tag.ends_with(&format!("-proxy-{}", v2patch::PROFILE)) {
        let ok = out.map(v2patch::is_ai_hop).unwrap_or(false);
        if !ok { return Err(format!("Gatekeeper AI 线路的出站不是 127.0.0.1:{}。", lines::AI_PORT)); }
        return Ok(Route { topology: Topology::Gatekeeper, node: String::new(), same_exit });
    }
    if matches!(tag.as_str(), "proxy" | "direct" | "block") || !tag.contains("-proxy-") {
        return Err(format!("gemini.google.com 没有分到 ikuuu 线路（当前出站：{tag}）。"));
    }
    if out.map(|n| s(n, "protocol") != "shadowsocks").unwrap_or(true) {
        return Err("Gemini 分流指向的节点不存在或类型发生变化。".into());
    }
    Ok(Route { topology: Topology::Legacy, node: tag[tag.find("-proxy-").unwrap() + 7..].to_string(), same_exit })
}

#[derive(Clone, Serialize, Debug, Default)]
pub struct Report {
    pub rows: Vec<Row>,
    pub ready: bool,
    pub node: String,
    pub ip: String,
    pub region: String,
    pub checked: String,
    pub summary: String,
    /// The old split layout is still active (Google sign-in on another exit).
    pub split: bool,
}

fn country_of(ip: &str) -> Option<String> {
    let o = procs::run(&paths::curl(), &["--silent".into(), "--max-time".into(), "8".into(), format!("https://ipinfo.io/{ip}/country")], Duration::from_secs(10));
    let cc = o.stdout.trim().to_string();
    (o.code == 0 && cc.len() == 2 && cc.chars().all(|c| c.is_ascii_alphabetic())).then_some(cc)
}

/// Plain request with no proxy setting: goes through the TUN exactly like a browser does.
fn web_probe() -> procs::Output {
    let a: Vec<String> = ["--silent", "--show-error", "--noproxy", "*", "--connect-timeout", "6", "--max-time", "9", "--output", "NUL", "--write-out", "%{http_code}", URL]
        .iter().map(|x| x.to_string()).collect();
    let mut o = procs::run(&paths::curl(), &a, Duration::from_secs(12));
    o.stdout = o.stdout.trim().to_string();
    o
}

pub fn inspect() -> Report {
    let mut r = Report { checked: paths::now_hms(), node: "尚未检查".into(), ip: "尚未检查".into(), region: "尚未检查".into(), ..Default::default() };
    let cfg = ag::resolve_config_path();
    let parsed = paths::read_text(&cfg).ok_or_else(|| "无法读取 v2rayN 配置文件。".to_string())
        .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|_| "配置文件为空或格式无效。".to_string()));
    let route = match parsed.and_then(|v| validate_rule(&v)) {
        Ok(x) => x,
        Err(e) => {
            r.node = "未分流".into();
            r.rows.push(Row { name: "分流规则".into(), detail: e, state: State::Fail });
            for n in ["Google 同出口", "出口地区", "网页连通"] { r.rows.push(Row { name: n.into(), detail: "分流规则未通过，跳过".into(), state: State::Pending }); }
            r.summary = "分流规则异常".into();
            return r;
        }
    };
    let gk = route.topology == Topology::Gatekeeper;
    if gk {
        let st = lines::status();
        r.node = if st.running { st.ai.node.clone() } else { "线路内核未运行".into() };
        r.rows.push(Row { name: "分流规则".into(), detail: format!("Google 全家 → Gatekeeper AI 线路（127.0.0.1:{}）· 所有程序，含浏览器", lines::AI_PORT), state: if st.running { State::Ok } else { State::Fail } });
    } else {
        r.node = route.node.clone();
        r.rows.push(Row { name: "分流规则".into(), detail: format!("gemini.google.com → ikuuu · {}（所有程序，含浏览器）", route.node), state: State::Ok });
    }
    r.split = !route.same_exit;
    r.rows.push(if route.same_exit {
        Row { name: "Google 同出口".into(), detail: "登录、人机验证和 Gemini 走同一个出口".into(), state: State::Ok }
    } else {
        Row { name: "Google 同出口".into(), detail: "Google 登录与人机验证走另一个出口，Gemini 可能能打开但发不出消息。到“线路”页切换到 Gatekeeper AI 线路可修复。".into(), state: State::Warn }
    });

    let exit = if gk {
        lines::exit_of(lines::AI_PORT).map(|e| (e.ip, Some(e.country).filter(|c| !c.is_empty())))
    } else {
        let mut res = Err(String::new());
        for i in 0..3 {
            if i > 0 { std::thread::sleep(Duration::from_millis(150)); }
            let o = ag::curl("https://api.ipify.org", false, true);
            if o.code == 0 { if let Ok(p) = o.stdout.parse::<std::net::IpAddr>() { res = Ok((p.to_string(), None)); break; } }
            res = Err(ag::probe_status(&o));
        }
        res
    };
    let mut region_ok = false;
    match exit {
        Err(e) => {
            r.ip = "未取得".into();
            r.region = "未知".into();
            r.rows.push(Row { name: "出口地区".into(), detail: format!("没有取得线路出口（{e}）"), state: State::Warn });
        }
        Ok((ip, cc)) => {
            r.ip = ip.clone();
            match cc.or_else(|| country_of(&ip)) {
                Some(cc) => {
                    region_ok = region_supported(&cc);
                    r.region = region_name(&cc);
                    let detail = if region_ok { format!("{ip} · {}，Gemini 支持这个地区", r.region) }
                        else { format!("{ip} · {}，Gemini 不对这个地区开放；请换到日本、美国、新加坡等节点", r.region) };
                    r.rows.push(Row { name: "出口地区".into(), detail, state: if region_ok { State::Ok } else { State::Fail } });
                }
                None => { r.region = "未知".into(); r.rows.push(Row { name: "出口地区".into(), detail: format!("{ip} · 地区查询失败"), state: State::Warn }); }
            }
        }
    }

    let mut ok = 0;
    let mut texts = Vec::new();
    for i in 0..3 {
        if i > 0 { std::thread::sleep(Duration::from_millis(150)); }
        let o = if gk { web_probe() } else { ag::curl(URL, false, false) };
        if o.code == 0 && (o.stdout == "200" || o.stdout.starts_with('3')) { ok += 1; }
        texts.push(ag::probe_status(&o));
    }
    let state = if ok == 3 { State::Ok } else if ok > 0 { State::Warn } else { State::Fail };
    r.rows.push(Row { name: "网页连通".into(), detail: format!("{ok} / 3 次成功 · {}", texts.join(" / ")), state });

    r.ready = region_ok && ok >= 2;
    r.summary = if r.ready && r.split { "能打开，但可能发不出消息" }
        else if r.ready { if ok == 3 { "检查通过，可以使用" } else { "检查通过（存在轻微 TLS 波动）" } }
        else if !region_ok && r.ip != "未取得" { "出口地区不受支持" }
        else { "连接不稳定" }.into();
    r
}

pub fn open() -> Result<(), String> {
    // Routing is by domain, so the default browser already goes through the line.
    std::process::Command::new("explorer.exe").arg(URL).spawn().map(|_| ()).map_err(|e| format!("无法打开浏览器：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg(rule: Value, out: Value) -> Value {
        json!({
            "routing": {"rules": [
                {"process": ["Claude", "claude"], "outboundTag": "proxy"},
                rule,
                {"domain": ["domain:gemini.google.com"], "outboundTag": "proxy"}
            ]},
            "outbounds": [{"tag": "proxy", "protocol": "vless"}, out]
        })
    }
    fn ss() -> Value { json!({"tag": "1-proxy-日本S01 | IEPL", "protocol": "shadowsocks"}) }
    fn gk_out(port: u16) -> Value { json!({"tag": "7-proxy-Gatekeeper-AI", "protocol": "socks", "settings": {"servers": [{"address": "127.0.0.1", "port": port}]}}) }

    #[test] fn legacy_rule_is_split() {
        let r = validate_rule(&cfg(json!({"domain": ["domain:gemini.google.com"], "outboundTag": "1-proxy-日本S01 | IEPL"}), ss())).unwrap();
        assert_eq!(r, Route { topology: Topology::Legacy, node: "日本S01 | IEPL".into(), same_exit: false });
    }
    #[test] fn gatekeeper_rule_same_exit() {
        let rule = json!({"domain": ["domain:gemini.google.com", "domain:google.com", "domain:googleapis.com", "domain:gstatic.com"], "outboundTag": "7-proxy-Gatekeeper-AI"});
        let r = validate_rule(&cfg(rule, gk_out(lines::AI_PORT))).unwrap();
        assert_eq!(r.topology, Topology::Gatekeeper);
        assert!(r.same_exit);
    }
    #[test] fn gatekeeper_flat_outbound_accepted() {
        let rule = json!({"domain": ["domain:gemini.google.com", "domain:google.com", "domain:googleapis.com", "domain:gstatic.com"], "outboundTag": "7-proxy-Gatekeeper-AI"});
        let out = json!({"tag": "7-proxy-Gatekeeper-AI", "protocol": "socks", "settings": {"address": "127.0.0.1", "port": 18390}});
        assert_eq!(validate_rule(&cfg(rule, out)).unwrap().topology, Topology::Gatekeeper);
    }
    #[test] fn gatekeeper_wrong_port_rejected() {
        let rule = json!({"domain": ["domain:gemini.google.com"], "outboundTag": "7-proxy-Gatekeeper-AI"});
        assert!(validate_rule(&cfg(rule, gk_out(7890))).is_err());
    }
    #[test] fn default_proxy_rejected() {
        assert!(validate_rule(&cfg(json!({"domain": ["domain:gemini.google.com"], "outboundTag": "proxy"}), ss())).is_err());
    }
    #[test] fn inbound_limited_rejected() {
        assert!(validate_rule(&cfg(json!({"inboundTag": ["socks2"], "domain": ["domain:gemini.google.com"], "outboundTag": "1-proxy-日本S01 | IEPL"}), ss())).is_err());
    }
    #[test] fn missing_node_rejected() {
        assert!(validate_rule(&cfg(json!({"domain": ["domain:gemini.google.com"], "outboundTag": "9-proxy-gone"}), ss())).is_err());
    }
    #[test] fn missing_rule_rejected() {
        assert!(validate_rule(&json!({"routing": {"rules": []}, "outbounds": []})).is_err());
    }
    #[test] fn regions() {
        assert!(region_supported("JP") && region_supported("us") && region_supported("SG"));
        assert!(!region_supported("HK") && !region_supported("CN") && !region_supported("") && !region_supported("XYZ"));
        assert_eq!(region_name("hk"), "香港（HK）");
    }
}

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, RichText, Sense, Stroke, StrokeKind, Vec2};
use serde_json::Value;

use crate::antigravity::{self as ag, State as AgState};
use crate::claude::{self, Code};
use crate::gemini;
use crate::lines;
use crate::v2patch;
use crate::{paths, procs, win, APP_TITLE, VERSION};

// ───────────────────────── palette ─────────────────────────

#[derive(Clone, Copy)]
struct Pal {
    bg: Color32, side: Color32, card: Color32, sunken: Color32, border: Color32,
    text: Color32, text2: Color32, text3: Color32,
    accent: Color32, accent_soft: Color32, on_accent: Color32,
    ok: Color32, ok_bg: Color32, warn: Color32, warn_bg: Color32, bad: Color32, bad_bg: Color32, info: Color32, info_bg: Color32,
}

const fn hex(c: u32) -> Color32 { Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8) }

const LIGHT: Pal = Pal {
    bg: hex(0xF4F5F7), side: hex(0xECEEF2), card: hex(0xFFFFFF), sunken: hex(0xF6F7F9), border: hex(0xE2E5EA),
    text: hex(0x15171C), text2: hex(0x50555F), text3: hex(0x8A909B),
    accent: hex(0x3D4FD1), accent_soft: hex(0xE6E9FB), on_accent: hex(0xFFFFFF),
    ok: hex(0x18865A), ok_bg: hex(0xE2F4EB), warn: hex(0xB26B00), warn_bg: hex(0xFCF0DA), bad: hex(0xCC3333), bad_bg: hex(0xFBE7E7), info: hex(0x5A6070), info_bg: hex(0xEDEFF3),
};

const DARK: Pal = Pal {
    bg: hex(0x111318), side: hex(0x0B0D11), card: hex(0x1A1D24), sunken: hex(0x15181E), border: hex(0x2A2E37),
    text: hex(0xEDEFF3), text2: hex(0xA6ACB8), text3: hex(0x6E7480),
    accent: hex(0x8C98FF), accent_soft: hex(0x262B4D), on_accent: hex(0x0E1020),
    ok: hex(0x4CC38A), ok_bg: hex(0x173327), warn: hex(0xF0B54A), warn_bg: hex(0x3A2E14), bad: hex(0xFF7A7A), bad_bg: hex(0x3D1D20), info: hex(0xA6ACB8), info_bg: hex(0x23262E),
};

#[derive(Clone, Copy, PartialEq)]
enum Tone { Ok, Warn, Bad, Info }

impl Pal {
    fn tone(&self, t: Tone) -> (Color32, Color32) {
        match t { Tone::Ok => (self.ok, self.ok_bg), Tone::Warn => (self.warn, self.warn_bg), Tone::Bad => (self.bad, self.bad_bg), Tone::Info => (self.info, self.info_bg) }
    }
}

fn bold(size: f32) -> FontId { FontId::new(size, FontFamily::Name("bold".into())) }
fn reg(size: f32) -> FontId { FontId::proportional(size) }

// ───────────────────────── state ─────────────────────────

#[derive(Clone, Copy, PartialEq)]
enum Page { Overview, Claude, Antigravity, Gemini, Lines, Settings }

#[derive(Clone, Copy, PartialEq)]
enum ThemeMode { Auto, Light, Dark }

enum Msg {
    Claude { action: &'static str, out: procs::Output },
    AgReport { report: ag::Report, launch: bool },
    AgMonitor { audit: ag::Audit, app: ag::AppState },
    GmReport(gemini::Report),
    LnStatus { status: lines::Status, mode: v2patch::Mode, blockers: Vec<String>, pending: bool, health: Option<(bool, String)>, guard: Option<String> },
    LnExit { port: u16, r: Result<lines::Exit, String> },
    LnTested(Result<Vec<lines::Member>, String>),
    LnDone { action: &'static str, r: Result<String, String> },
    PatchStep(String),
}

#[derive(Clone)]
enum Act {
    Core(&'static str, Option<&'static str>),
    AgLaunchAnyway,
    DesktopOnly(bool),
    Patch,
    Rollback,
    RemoveSub(String),
}

enum Dialog {
    Confirm { title: String, body: String, yes: String, act: Act },
    Rename { id: &'static str, text: String },
}

struct ClaudeView {
    busy: Option<(&'static str, Instant)>,
    check: Option<claude::CheckResult>,
    status: (String, Tone),
    banner: String,
    account_ui: claude::AccountUi,
    current: &'static str,
    desktop: claude::Desktop,
    guard: claude::Guard,
    deferred: bool,
    provider: String,
    snapshots: [Option<String>; 2],
}

struct GmView {
    busy: Option<Instant>,
    report: Option<gemini::Report>,
    banner: String,
}

struct LnView {
    busy: Option<(&'static str, Instant)>,
    status: Option<lines::Status>,
    mode: v2patch::Mode,
    blockers: Vec<String>,
    pending: bool,
    health: Option<(bool, String)>,
    exit_ai: Option<Result<lines::Exit, String>>,
    exit_dl: Option<Result<lines::Exit, String>>,
    banner: (String, Tone),
    tested: std::collections::HashMap<String, Option<u32>>,
    add_name: String,
    add_url: String,
    patch_log: Vec<String>,
    refreshing: bool,
    last_refresh: Instant,
}

struct AgView {
    busy: Option<Instant>,
    report: Option<ag::Report>,
    banner: String,
    app: ag::AppState,
    monitoring: bool,
    monitor_inflight: bool,
    last_monitor: Instant,
    alert: Option<String>,
}

pub struct LaunchOptions {
    pub page: Option<String>,
    pub theme: Option<String>,
    pub no_auto_check: bool,
}

pub struct GkApp {
    skip_auto: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    page: Page,
    theme: ThemeMode,
    dark: bool,
    pal: Pal,
    auto_check: bool,
    first_frame: bool,
    styled_for: Option<bool>,
    last_poll: Instant,
    dialog: Option<Dialog>,
    c: ClaudeView,
    a: AgView,
    g: GmView,
    l: LnView,
    mascot: std::collections::HashMap<&'static str, egui::TextureHandle>,
    logo: Option<egui::TextureHandle>,
    mood: &'static str,
    mood_since: Instant,
}

fn ui_settings_path() -> std::path::PathBuf { paths::base().join("ui-settings.json") }

impl GkApp {
    pub fn new(cc: &eframe::CreationContext<'_>, launch: LaunchOptions) -> Self {
        install_fonts(&cc.egui_ctx);
        let s = paths::read_json(&ui_settings_path()).unwrap_or(Value::Null);
        let theme = match launch.theme.as_deref().or(s.get("theme").and_then(Value::as_str)) { Some("light") => ThemeMode::Light, Some("dark") => ThemeMode::Dark, _ => ThemeMode::Auto };
        let auto_check = s.get("autoCheck").and_then(Value::as_bool).unwrap_or(true);
        let (tx, rx) = channel();
        let page = match launch.page.as_deref() { Some("claude") => Page::Claude, Some("antigravity") => Page::Antigravity, Some("gemini") => Page::Gemini, Some("lines") => Page::Lines, Some("settings") => Page::Settings, _ => Page::Overview };
        let mut app = GkApp {
            mascot: Default::default(), logo: None, mood: "idle", mood_since: Instant::now(),
            skip_auto: launch.no_auto_check, tx, rx, page, theme, dark: false, pal: LIGHT, auto_check, first_frame: true, styled_for: None,
            last_poll: Instant::now() - Duration::from_secs(60), dialog: None,
            c: ClaudeView {
                busy: None, check: None, status: ("尚未检查".into(), Tone::Info), banner: String::new(),
                account_ui: Default::default(), current: "none", desktop: Default::default(), guard: Default::default(),
                deferred: false, provider: "auto".into(), snapshots: [None, None],
            },
            a: AgView {
                busy: None, report: None, banner: String::new(), app: Default::default(), monitoring: false,
                monitor_inflight: false, last_monitor: Instant::now(), alert: None,
            },
            g: GmView { busy: None, report: None, banner: String::new() },
            l: LnView {
                busy: None, status: None, mode: v2patch::current_mode(), blockers: Vec::new(), pending: false, health: None, exit_ai: None, exit_dl: None,
                banner: (String::new(), Tone::Info), tested: Default::default(), add_name: String::new(), add_url: String::new(),
                patch_log: Vec::new(), refreshing: false, last_refresh: Instant::now() - Duration::from_secs(60),
            },
        };
        app.apply_theme(&cc.egui_ctx);
        app.poll_local();
        app
    }

    fn save_settings(&self) {
        let theme = match self.theme { ThemeMode::Auto => "auto", ThemeMode::Light => "light", ThemeMode::Dark => "dark" };
        let v = serde_json::json!({ "autoCheck": self.auto_check, "theme": theme });
        let _ = paths::write_atomic(&ui_settings_path(), &serde_json::to_string_pretty(&v).unwrap());
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        self.dark = match self.theme { ThemeMode::Auto => win::system_prefers_dark(), ThemeMode::Light => false, ThemeMode::Dark => true };
        self.pal = if self.dark { DARK } else { LIGHT };
        let p = self.pal;
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = p.bg;
        v.window_fill = p.card;
        v.window_stroke = Stroke::new(1.0, p.border);
        v.window_corner_radius = CornerRadius::same(14);
        v.extreme_bg_color = p.sunken;
        v.faint_bg_color = p.sunken;
        v.override_text_color = Some(p.text);
        v.selection.bg_fill = p.accent;
        v.selection.stroke = Stroke::new(1.0, p.on_accent);
        v.hyperlink_color = p.accent;
        for (w, fill) in [(&mut v.widgets.inactive, p.sunken), (&mut v.widgets.hovered, p.accent_soft), (&mut v.widgets.active, p.accent_soft)] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.corner_radius = CornerRadius::same(8);
            w.bg_stroke = Stroke::new(1.0, p.border);
            w.fg_stroke = Stroke::new(1.0, p.text);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
        v.widgets.noninteractive.corner_radius = CornerRadius::same(8);
        let theme = if self.dark { egui::Theme::Dark } else { egui::Theme::Light };
        ctx.set_theme(theme);
        ctx.set_visuals_of(theme, v);
        ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = Vec2::new(10.0, 10.0);
            s.spacing.button_padding = Vec2::new(14.0, 7.0);
            s.spacing.interact_size.y = 32.0;
            s.text_styles.insert(egui::TextStyle::Body, reg(14.0));
            s.text_styles.insert(egui::TextStyle::Button, reg(14.0));
            s.text_styles.insert(egui::TextStyle::Small, reg(12.0));
            s.text_styles.insert(egui::TextStyle::Heading, bold(22.0));
        });
        self.styled_for = None;
    }

    // ───────────── background work ─────────────

    fn spawn_claude(&mut self, ctx: &egui::Context, action: &'static str, account: Option<&'static str>) {
        if self.c.busy.is_some() { return; }
        self.c.busy = Some((action, Instant::now()));
        self.c.status = (if matches!(action, "checkdetail" | "check-and-adapt") { "正在检查" } else { "正在处理" }.into(), Tone::Info);
        self.c.banner = match action {
            "check-and-adapt" => "正在检查。Claude 版本变化需要更新防直连规则时，会弹出管理员确认。",
            "checkdetail" => "正在检查，窗口可以照常使用。",
            "launch-desktop" => "正在复核环境并启动 Claude。",
            "switch" => "正在校验账号存档，可能需要几分钟。",
            "export-report" => "正在导出脱敏报告。",
            _ => "正在更新保护设置。",
        }.into();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let out = claude::run_core(action, account);
            let _ = tx.send(Msg::Claude { action, out });
            ctx.request_repaint();
        });
    }

    fn spawn_ag_check(&mut self, ctx: &egui::Context, launch: bool) {
        if self.a.busy.is_some() { return; }
        self.a.busy = Some(Instant::now());
        self.a.alert = None;
        self.a.banner = "正在核验专用入口、Claude 保护，并对 Google 接口依次探测 3 轮…".into();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let report = ag::inspect();
            ag::save(&report);
            let _ = tx.send(Msg::AgReport { report, launch });
            ctx.request_repaint();
        });
    }

    fn spawn_gm_check(&mut self, ctx: &egui::Context) {
        if self.g.busy.is_some() { return; }
        self.g.busy = Some(Instant::now());
        self.g.banner = String::new();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = gemini::inspect();
            let _ = tx.send(Msg::GmReport(r));
            ctx.request_repaint();
        });
    }

    fn spawn_ln_refresh(&mut self, ctx: &egui::Context, with_exit: bool) {
        if self.l.refreshing { return; }
        // The first refresh always measures the exits, whoever triggers it.
        let with_exit = with_exit || self.l.exit_ai.is_none();
        self.l.refreshing = true;
        self.l.last_refresh = Instant::now();
        let want_health = self.l.health.is_none();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let status = lines::status();
            let running = status.running;
            let mode = v2patch::current_mode();
            // Once v2rayN runs the new layout: audit Claude's protection once and make sure the
            // bodyguard has the audit rules that understand it.
            let (health, guard) = if mode == v2patch::Mode::Gatekeeper && want_health {
                (Some(v2patch::protection_healthy()), v2patch::refresh_bodyguard())
            } else { (None, None) };
            let _ = tx.send(Msg::LnStatus { status, mode, blockers: v2patch::blockers(), pending: v2patch::db_patched(), health, guard });
            ctx.request_repaint();
            if with_exit && running {
                for port in [lines::AI_PORT, lines::DL_PORT] {
                    let r = lines::exit_of(port);
                    let _ = tx.send(Msg::LnExit { port, r });
                    ctx.request_repaint();
                }
            }
        });
    }

    fn spawn_ln(&mut self, ctx: &egui::Context, action: &'static str, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
        if self.l.busy.is_some() { return; }
        self.l.busy = Some((action, Instant::now()));
        self.l.banner = (match action {
            "start" | "restart" => "正在启动线路内核…",
            "smart-ai" | "smart-dl" => "正在给候选节点测速…",
            "update" => "正在更新订阅…",
            "rollback" => "正在写回旧路由…",
            _ => "正在处理…",
        }.into(), Tone::Info);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = f();
            let _ = tx.send(Msg::LnDone { action, r });
            ctx.request_repaint();
        });
    }

    fn spawn_ln_test(&mut self, ctx: &egui::Context, group: &'static str) {
        if self.l.busy.is_some() { return; }
        self.l.busy = Some(("test", Instant::now()));
        self.l.banner = ("正在测速…".into(), Tone::Info);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = lines::test_group(group);
            let summary = match &r {
                Ok(v) => Ok(format!("测速完成：{} 个节点可用，最快 {}", v.iter().filter(|m| m.delay.is_some()).count(),
                    v.iter().find(|m| m.delay.is_some()).map(|m| format!("{} · {}ms", m.name, m.delay.unwrap_or(0))).unwrap_or_else(|| "无".into()))),
                Err(e) => Err(e.clone()),
            };
            let _ = tx.send(Msg::LnTested(r));
            let _ = tx.send(Msg::LnDone { action: "test", r: summary });
            ctx.request_repaint();
        });
    }

    fn spawn_patch(&mut self, ctx: &egui::Context) {
        if self.l.busy.is_some() { return; }
        self.l.busy = Some(("patch", Instant::now()));
        self.l.patch_log.clear();
        self.l.banner = ("正在写入 v2rayN 路由…".into(), Tone::Info);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let step = |t: &str| { let _ = tx.send(Msg::PatchStep(t.to_string())); ctx.request_repaint(); };
            let r = v2patch::apply(&step);
            let _ = tx.send(Msg::LnDone { action: "patch", r });
            ctx.request_repaint();
        });
    }

    fn spawn_ag_monitor(&mut self, ctx: &egui::Context) {
        self.a.monitor_inflight = true;
        self.a.last_monitor = Instant::now();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let audit = ag::check_routing();
            let app = ag::app_state();
            let _ = tx.send(Msg::AgMonitor { audit, app });
            ctx.request_repaint();
        });
    }

    fn handle(&mut self, ctx: &egui::Context, msg: Msg) {
        match msg {
            Msg::Claude { action, out } => {
                self.c.busy = None;
                let failed_line = out.stdout.lines().any(|l| l.trim_start().starts_with("FAIL:"));
                if matches!(action, "checkdetail" | "check-and-adapt") || (action == "fix" && out.stdout.contains("代理内核=")) {
                    let r = claude::parse_check(&out.stdout);
                    self.apply_claude_check(r);
                    if out.code != 0 || !out.stderr.trim().is_empty() {
                        self.c.banner = "检查过程中出现错误，请打开检查记录核对。网络配置没有被修改。".into();
                    }
                } else if out.code != 0 || failed_line {
                    self.c.status = ("没有完成".into(), Tone::Bad);
                    let m = claude::clean_message(&out.stdout);
                    self.c.banner = if m.is_empty() { "核心脚本没有返回结果，请打开检查记录。".into() } else { m };
                } else {
                    let m = claude::clean_message(&out.stdout);
                    match action {
                        "export-report" => { self.c.status = ("报告已导出".into(), Tone::Ok); self.c.banner = m; }
                        "switch" | "launch-desktop" => { self.c.status = ("已启动".into(), Tone::Ok); self.c.banner = m; }
                        _ => { self.c.banner = m; self.spawn_claude(ctx, "checkdetail", None); }
                    }
                }
                self.poll_local();
            }
            Msg::AgReport { report, launch } => {
                self.a.busy = None;
                self.a.app = ag::AppState { running: report.app_running, protected: report.app_protected, main_pid: report.app_pid, detail: report.app_detail.clone() };
                self.a.banner = String::new();
                if report.app_protected { self.a.monitoring = true; }
                let local = report.local_ready;
                let ready = report.ready;
                let running = report.app_running;
                let protected = report.app_protected;
                self.a.report = Some(report);
                if launch {
                    if running {
                        self.a.banner = if protected { "Antigravity 已经在受保护运行，无需重复启动。".into() } else { "Antigravity 已在运行但没有带 7891 代理参数，请先完全退出再启动。".into() };
                    } else if ag::launch_allowed(local, ready, false) {
                        self.launch_ag();
                    } else if local {
                        self.dialog = Some(Dialog::Confirm {
                            title: "线路不稳定".into(),
                            body: "Google 接口探测没有稳定通过（至少需要 3 次中成功 2 次）。专用入口和 Claude 保护都已核验通过。仍要尝试启动 Antigravity 吗？".into(),
                            yes: "仍然启动".into(),
                            act: Act::AgLaunchAnyway,
                        });
                    } else {
                        self.a.banner = "本地检查没有通过，不能启动。请先处理上面标红的项目。".into();
                    }
                }
            }
            Msg::LnStatus { status, mode, blockers, pending, health, guard } => {
                self.l.refreshing = false;
                self.l.status = Some(status);
                if mode != self.l.mode { self.l.health = None; }
                self.l.mode = mode;
                self.l.blockers = blockers;
                self.l.pending = pending;
                if health.is_some() { self.l.health = health; }
                if let Some(g) = guard { self.l.patch_log.push(g); }
            }
            Msg::LnExit { port, r } => {
                if port == lines::AI_PORT { self.l.exit_ai = Some(r); } else { self.l.exit_dl = Some(r); }
            }
            Msg::LnTested(r) => {
                if let Ok(v) = r { for m in v { self.l.tested.insert(m.name, m.delay); } }
            }
            Msg::PatchStep(t) => self.l.patch_log.push(t),
            Msg::LnDone { action, r } => {
                self.l.busy = None;
                let ok = r.is_ok();
                self.l.banner = match r { Ok(t) => (t, Tone::Ok), Err(e) => (e, Tone::Bad) };
                let exit = matches!(action, "start" | "restart" | "select" | "smart-ai" | "smart-dl" | "toggle" | "remove" | "patch" | "rollback");
                self.l.refreshing = false;
                self.spawn_ln_refresh(ctx, exit);
                if ok && matches!(action, "patch" | "rollback") { self.spawn_gm_check(ctx); self.spawn_ag_check(ctx, false); }
            }
            Msg::GmReport(r) => {
                self.g.busy = None;
                self.g.report = Some(r);
            }
            Msg::AgMonitor { audit, app } => {
                self.a.monitor_inflight = false;
                self.a.app = app.clone();
                if !app.running {
                    self.a.monitoring = false;
                    self.a.alert = None;
                    self.a.banner = "Antigravity 已退出，后台监测已停止。".into();
                    ag::log("Antigravity exited; monitor stopped");
                } else if !audit.all_ok() {
                    let why = if audit.detail.is_empty() { "7891 专用入口或 Claude 保护状态发生变化".into() } else { audit.detail.clone() };
                    if self.a.alert.is_none() { ag::log(&format!("Monitor warning: {why}")); }
                    self.a.alert = Some(why);
                } else if self.a.alert.take().is_some() {
                    self.a.banner = "7891 专用入口与 Claude 保护已恢复正常。".into();
                    ag::log("Monitor recovered");
                }
            }
        }
    }

    fn launch_ag(&mut self) {
        match ag::launch() {
            Ok(pid) => {
                ag::log(&format!("Antigravity launched via dedicated proxy, PID {pid}"));
                self.a.banner = format!("Antigravity 已通过专用入口启动（PID {pid}）。账号登录与对话请在 Antigravity 中验证。");
                self.a.monitoring = true;
                self.a.last_monitor = Instant::now();
            }
            Err(e) => { ag::log(&e); self.a.banner = e; }
        }
    }

    fn apply_claude_check(&mut self, r: claude::CheckResult) {
        let (fail, warn) = (r.count(Code::Fail), r.count(Code::Warn));
        self.c.status = if !r.complete() { ("结果不完整".into(), Tone::Bad) }
            else if fail > 0 { (format!("{fail} 项需要处理"), Tone::Bad) }
            else if warn > 0 { ("可以启动 · 有提示".into(), Tone::Warn) }
            else { ("可以启动".into(), Tone::Ok) };
        self.c.banner = if !r.complete() { "检查结果缺失或重复，请重新检查。".into() }
            else if fail > 0 { "下面列出了没有通过的项目，处理后再检查一次。Gatekeeper 不会自动修改代理客户端、网卡或 DNS。".into() }
            else if warn > 0 { format!("全部检查已返回，{warn} 项是提示，不影响启动。") }
            else { "全部检查通过。".into() };
        self.c.check = Some(r);
    }

    fn poll_local(&mut self) {
        self.last_poll = Instant::now();
        self.c.account_ui = claude::read_account_ui();
        self.c.current = claude::current_account();
        self.c.desktop = claude::desktop_state();
        self.c.guard = claude::guard_state();
        self.c.deferred = claude::deferred();
        self.c.provider = claude::proxy_provider();
        self.c.snapshots = [claude::snapshot_time("A"), claude::snapshot_time("B")];
        if self.a.busy.is_none() { self.a.app = ag::app_state(); }
    }

    fn run_act(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Core(a, acct) => self.spawn_claude(ctx, a, acct),
            Act::AgLaunchAnyway => {
                let local = self.a.report.as_ref().map(|r| r.local_ready).unwrap_or(false);
                if ag::launch_allowed(local, false, true) { self.launch_ag(); }
            }
            Act::Patch => self.spawn_patch(ctx),
            Act::Rollback => self.spawn_ln(ctx, "rollback", v2patch::rollback),
            Act::RemoveSub(name) => self.spawn_ln(ctx, "remove", move || lines::remove_provider(&name).map(|_| format!("已删除订阅“{name}”。"))),
            Act::DesktopOnly(on) => {
                match claude::set_desktop_only(on) {
                    Ok(()) => self.c.banner = if on { "已切换为只用一个账号。".into() } else { "已恢复双账号。".into() },
                    Err(e) => self.c.banner = format!("没有保存：{e}"),
                }
                self.poll_local();
            }
        }
    }

    fn account_name(&self, id: &str) -> String {
        let n = if id == "B" { &self.c.account_ui.name_b } else { &self.c.account_ui.name_a };
        n.clone().unwrap_or_else(|| if id == "B" { "备用账号".into() } else { "主账号".into() })
    }

    fn claude_passed(&self) -> bool { self.c.check.as_ref().map(|c| c.passed()).unwrap_or(false) }

    fn claude_available(&self) -> bool {
        self.claude_passed() && self.c.busy.is_none() && !self.c.desktop.running && !self.c.desktop.unknown && !self.c.deferred
    }

    fn claude_hint(&self) -> String {
        let main_slot = matches!(self.c.current, "A" | "none");
        let only = self.c.account_ui.desktop_only;
        if self.c.deferred { "目前是仅检测模式，启动功能还没启用。".into() }
        else if only && !main_slot { "桌面版当前是备用账号。关闭“只用一个账号”后可以切回主账号。".into() }
        else if self.c.desktop.running { if only { "Claude 已经打开，可以直接使用。".into() } else { "切换账号前，请先完全退出 Claude（包括托盘图标）。".into() } }
        else if self.c.desktop.unknown { "无法确认 Claude 已退出，请检查托盘后再试。".into() }
        else if self.c.busy.is_some() { "正在处理，请稍候。".into() }
        else if !self.claude_passed() { if self.c.check.is_some() { "有项目没有通过，处理后再检查一次。".into() } else { "先检查环境，全部通过后才能启动。".into() } }
        else if only { "VS Code 和终端里的 Claude Code 登录不受影响。".into() }
        else { format!("{}第一次使用时需要在 Claude 里登录。", self.account_name("B")) }
    }

    fn check_all(&mut self, ctx: &egui::Context, adapt: bool) {
        self.spawn_claude(ctx, if adapt { "check-and-adapt" } else { "checkdetail" }, None);
        self.spawn_ag_check(ctx, false);
        self.spawn_gm_check(ctx);
        self.spawn_ln_refresh(ctx, true);
    }
}

// ───────────────────────── frame loop ─────────────────────────

impl eframe::App for GkApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if self.styled_for != Some(self.dark) {
            if let Some(h) = win::own_window(APP_TITLE) {
                let rgb = |c: Color32| [c.r(), c.g(), c.b()];
                win::style_title_bar(h, self.dark, rgb(self.pal.bg), rgb(self.pal.text));
                win::set_window_icon(h);
                self.styled_for = Some(self.dark);
            }
        }
        if self.first_frame {
            self.first_frame = false;
            if self.auto_check && !self.skip_auto {
                self.check_all(&ctx, false);
                self.c.banner = "打开时自动检查一次（只读检查，不会请求管理员权限）。".into();
            }
        }

        while let Ok(m) = self.rx.try_recv() { self.handle(&ctx, m); }

        if self.last_poll.elapsed() >= Duration::from_secs(3) {
            if self.c.busy.is_none() { self.poll_local(); } else { self.last_poll = Instant::now(); }
            if self.theme == ThemeMode::Auto && win::system_prefers_dark() != self.dark { self.apply_theme(&ctx); }
        }
        if matches!(self.page, Page::Lines | Page::Overview) && !self.l.refreshing && self.l.last_refresh.elapsed() >= Duration::from_secs(15) {
            self.spawn_ln_refresh(&ctx, false);
        }
        if self.a.monitoring && !self.a.monitor_inflight && self.a.busy.is_none() && self.a.last_monitor.elapsed() >= Duration::from_secs(15) {
            self.spawn_ag_monitor(&ctx);
        }

        if ctx.input(|i| i.viewport().close_requested()) {
            if matches!(self.c.busy, Some(("switch", _))) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.c.banner = "正在写入账号存档，请等完成后再关闭窗口。".into();
            }
        }

        let p = self.pal;
        egui::Panel::left("nav")
            .exact_size(212.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.side).inner_margin(Margin { left: 14, right: 14, top: 18, bottom: 14 }))
            .show(ui, |ui| self.nav(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.bg).inner_margin(Margin { left: 28, right: 28, top: 22, bottom: 16 }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    match self.page {
                        Page::Overview => self.page_overview(ui),
                        Page::Claude => self.page_claude(ui),
                        Page::Antigravity => self.page_ag(ui),
                        Page::Gemini => self.page_gemini(ui),
                        Page::Lines => self.page_lines(ui),
                        Page::Settings => self.page_settings(ui),
                    }
                    ui.add_space(8.0);
                });
            });

        self.dialogs(&ctx);

        let busy = self.c.busy.is_some() || self.a.busy.is_some() || self.g.busy.is_some() || self.l.busy.is_some();
        ctx.request_repaint_after(if busy { Duration::from_millis(250) } else { Duration::from_secs(1) });
    }
}

// ───────────────────────── widgets ─────────────────────────

fn card<R>(ui: &mut egui::Ui, p: &Pal, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(18))
        .show(ui, |ui| { ui.set_width(ui.available_width()); add(ui) })
        .inner
}

fn chip(ui: &mut egui::Ui, p: &Pal, text: &str, tone: Tone, pulse: bool) {
    let (fg, bg) = p.tone(tone);
    egui::Frame::new().fill(bg).corner_radius(CornerRadius::same(255)).inner_margin(Margin { left: 10, right: 12, top: 4, bottom: 4 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
            if pulse {
                let t = ui.input(|i| i.time) as f32;
                let k = (t * 1.6).fract();
                ui.painter().circle_filled(rect.center(), 4.0 + 5.0 * k, fg.gamma_multiply(0.45 * (1.0 - k)));
            }
            ui.painter().circle_filled(rect.center(), 4.0, fg);
            ui.label(RichText::new(text).font(bold(13.0)).color(fg));
        });
    });
}

fn status_icon(ui: &mut egui::Ui, p: &Pal, tone: Option<Tone>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
    let painter = ui.painter();
    let c = rect.center();
    match tone {
        None => { painter.circle_stroke(c, 8.0, Stroke::new(1.6, p.text3)); }
        Some(t) => {
            let (fg, bg) = p.tone(t);
            painter.circle_filled(c, 11.0, bg);
            let s = Stroke::new(2.0, fg);
            match t {
                Tone::Ok => { painter.line(vec![c + Vec2::new(-4.5, 0.2), c + Vec2::new(-1.2, 3.6), c + Vec2::new(4.8, -3.4)], s); }
                Tone::Warn => { painter.line_segment([c + Vec2::new(0.0, -4.5), c + Vec2::new(0.0, 1.5)], s); painter.circle_filled(c + Vec2::new(0.0, 4.6), 1.3, fg); }
                Tone::Bad => { painter.line_segment([c + Vec2::new(-3.8, -3.8), c + Vec2::new(3.8, 3.8)], s); painter.line_segment([c + Vec2::new(3.8, -3.8), c + Vec2::new(-3.8, 3.8)], s); }
                Tone::Info => { painter.circle_filled(c, 2.0, fg); }
            }
        }
    }
}

fn button(ui: &mut egui::Ui, p: &Pal, text: &str, primary: bool, enabled: bool) -> egui::Response {
    let (fill, fg, stroke) = if primary { (p.accent, p.on_accent, Stroke::NONE) } else { (p.card, p.text, Stroke::new(1.0, p.border)) };
    let b = egui::Button::new(RichText::new(text).font(if primary { bold(14.0) } else { reg(14.0) }).color(fg))
        .fill(fill).stroke(stroke).corner_radius(CornerRadius::same(9)).min_size(Vec2::new(0.0, 36.0));
    ui.add_enabled(enabled, b)
}

/// Pill switch. Returns true when clicked (the caller decides what the click means).
fn switch(ui: &mut egui::Ui, p: &Pal, on: bool, enabled: bool) -> bool {
    let size = Vec2::new(42.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let t = ui.ctx().animate_bool_with_time(resp.id, on, 0.15);
    let fill = if on { p.accent } else { p.sunken };
    let alpha = if enabled { 1.0 } else { 0.45 };
    ui.painter().rect(rect, CornerRadius::same(12), fill.gamma_multiply(alpha), Stroke::new(1.0, if on { p.accent } else { p.border }), StrokeKind::Inside);
    let x = egui::lerp((rect.left() + 12.0)..=(rect.right() - 12.0), t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 8.0, if on { p.on_accent } else { p.text3 }.gamma_multiply(alpha));
    if enabled { resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand); }
    resp.clicked()
}

fn setting_row(ui: &mut egui::Ui, p: &Pal, title: &str, sub: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 220.0).max(200.0));
            ui.label(RichText::new(title).font(bold(14.0)));
            if !sub.is_empty() { ui.label(RichText::new(sub).font(reg(12.5)).color(p.text2)); }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
}

fn divider(ui: &mut egui::Ui, p: &Pal) {
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.left()..=r.right(), r.top(), Stroke::new(1.0, p.border));
    ui.add_space(1.0);
}

fn tile(ui: &mut egui::Ui, p: &Pal, width: f32, title: &str, value: &str, sub: &str, tone: Tone) {
    let inner = (width - 30.0).max(40.0);
    ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
        egui::Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_width(inner);
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (fg, _) = p.tone(tone);
                let (r, _) = ui.allocate_exact_size(Vec2::new(6.0, 14.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.0, fg);
                ui.label(RichText::new(title).font(reg(12.0)).color(p.text2));
            });
            ui.add(egui::Label::new(RichText::new(value).font(bold(16.0))).truncate());
            ui.add(egui::Label::new(RichText::new(if sub.is_empty() { " " } else { sub }).font(reg(12.0)).color(p.text3)).truncate());
        });
    });
}

fn tiles_row(ui: &mut egui::Ui, items: Vec<(String, String, String, Tone)>, p: &Pal) {
    let gap = 12.0;
    let n = items.len() as f32;
    let w = ((ui.available_width() - gap * (n - 1.0)) / n).floor() - 1.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (t, v, s, tone) in items { tile(ui, p, w, &t, &v, &s, tone); }
    });
}

fn check_line(ui: &mut egui::Ui, p: &Pal, title: &str, detail: &str, tone: Option<Tone>, badge: &str) {
    ui.horizontal(|ui| {
        status_icon(ui, p, tone);
        ui.add_space(2.0);
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 70.0).max(120.0));
            ui.label(RichText::new(title).font(bold(14.0)));
            ui.add(egui::Label::new(RichText::new(detail).font(reg(12.5)).color(p.text2)).wrap());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let c = tone.map(|t| p.tone(t).0).unwrap_or(p.text3);
            ui.label(RichText::new(badge).font(reg(12.0)).color(c));
        });
    });
}

fn banner(ui: &mut egui::Ui, p: &Pal, text: &str, tone: Tone) {
    if text.is_empty() { return; }
    let (fg, bg) = p.tone(tone);
    egui::Frame::new().fill(bg).corner_radius(CornerRadius::same(10)).inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 10 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(text).font(reg(13.0)).color(if tone == Tone::Info { p.text } else { fg })).wrap());
    });
}

fn page_header(ui: &mut egui::Ui, p: &Pal, title: &str, sub: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).font(bold(24.0)));
            ui.label(RichText::new(sub).font(reg(13.0)).color(p.text2));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
    ui.add_space(6.0);
}

fn code_tone(c: Code) -> Option<Tone> {
    match c { Code::Ok => Some(Tone::Ok), Code::Warn => Some(Tone::Warn), Code::Fail => Some(Tone::Bad), Code::Pending => None }
}
fn ag_tone(s: AgState) -> Option<Tone> {
    match s { AgState::Ok => Some(Tone::Ok), AgState::Warn => Some(Tone::Warn), AgState::Fail => Some(Tone::Bad), AgState::Pending => None }
}
/// Node names carry flag emoji that the UI font can't draw; show them without.
fn nice(n: &str) -> String {
    let t: String = n.chars().filter(|c| !('\u{1F1E6}'..='\u{1F1FF}').contains(c) && *c != '\u{FE0F}').collect();
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn badge_text(t: Option<Tone>) -> &'static str {
    match t { Some(Tone::Ok) => "通过", Some(Tone::Warn) => "提示", Some(Tone::Bad) => "失败", _ => "等待" }
}

// ───────────────────────── pages ─────────────────────────

impl GkApp {
    fn nav(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        ui.horizontal(|ui| {
            self.draw_logo(ui, 36.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("Gatekeeper").font(bold(17.0)));
                ui.label(RichText::new("守门人").font(reg(12.0)).color(p.text3));
            });
        });
        ui.add_space(22.0);
        let items = [
            (Page::Overview, "总览", None),
            (Page::Claude, "Claude", Some(self.claude_tone())),
            (Page::Antigravity, "Antigravity", Some(self.ag_tone())),
            (Page::Gemini, "Gemini", Some(self.gm_status().1)),
            (Page::Lines, "线路", Some(self.ln_status().1)),
            (Page::Settings, "设置", None),
        ];
        for (page, label, tone) in items {
            let selected = self.page == page;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
            let fill = if selected { p.card } else if resp.hovered() { p.card.gamma_multiply(0.6) } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
            if selected {
                ui.painter().rect_filled(egui::Rect::from_min_size(rect.left_top() + Vec2::new(0.0, 10.0), Vec2::new(3.0, 18.0)), CornerRadius::same(2), p.accent);
            }
            ui.painter().text(rect.left_center() + Vec2::new(16.0, 0.0), egui::Align2::LEFT_CENTER, label,
                if selected { bold(14.5) } else { reg(14.5) }, if selected { p.text } else { p.text2 });
            if let Some(t) = tone {
                let (fg, _) = p.tone(t);
                ui.painter().circle_filled(rect.right_center() - Vec2::new(14.0, 0.0), 4.0, fg);
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.page = page; }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.label(RichText::new(format!("v{VERSION}")).font(reg(11.5)).color(p.text3));
            ui.horizontal(|ui| {
                for (mode, label) in [(ThemeMode::Auto, "自动"), (ThemeMode::Light, "浅色"), (ThemeMode::Dark, "深色")] {
                    let sel = self.theme == mode;
                    let b = egui::Button::new(RichText::new(label).font(reg(12.0)).color(if sel { p.on_accent } else { p.text2 }))
                        .fill(if sel { p.accent } else { Color32::TRANSPARENT }).stroke(Stroke::NONE).corner_radius(CornerRadius::same(7)).min_size(Vec2::new(0.0, 26.0));
                    if ui.add(b).clicked() && !sel {
                        self.theme = mode;
                        self.save_settings();
                        let ctx = ui.ctx().clone();
                        self.apply_theme(&ctx);
                    }
                }
            });
        });
    }

    fn claude_tone(&self) -> Tone {
        if self.c.busy.is_some() { return Tone::Info; }
        self.c.status.1
    }

    fn ag_tone(&self) -> Tone {
        if self.a.busy.is_some() { return Tone::Info; }
        if self.a.alert.is_some() { return Tone::Bad; }
        match &self.a.report {
            None => Tone::Info,
            Some(r) if !r.local_ready => Tone::Bad,
            Some(r) if r.ready && r.rows.iter().all(|x| x.state == AgState::Ok) => Tone::Ok,
            Some(r) if r.ready => Tone::Warn,
            Some(_) => Tone::Bad,
        }
    }

    fn ag_status(&self) -> (String, Tone, bool) {
        if let Some(t) = self.a.busy { return (format!("正在检查 · {} 秒", t.elapsed().as_secs()), Tone::Info, true); }
        if self.a.alert.is_some() { return ("会话监测警告".into(), Tone::Bad, false); }
        match &self.a.report {
            None => ("尚未检查".into(), Tone::Info, false),
            Some(r) => (r.summary.clone(), self.ag_tone(), false),
        }
    }

    fn claude_status(&self) -> (String, Tone, bool) {
        if let Some((a, t)) = self.c.busy {
            let verb = if matches!(a, "checkdetail" | "check-and-adapt") { "正在检查" } else { "正在处理" };
            return (format!("{verb} · {} 秒", t.elapsed().as_secs()), Tone::Info, true);
        }
        (self.c.status.0.clone(), self.c.status.1, false)
    }

    fn claude_button_labels(&self) -> (String, String) {
        if self.c.desktop.running { return ("Claude 正在运行".into(), String::new()); }
        if self.c.account_ui.desktop_only { return ("启动 Claude".into(), String::new()); }
        let a = format!("{}{}", if matches!(self.c.current, "A" | "none") { "启动" } else { "切换到" }, self.account_name("A"));
        let b = format!("{}{}", if self.c.current == "B" { "启动" } else { "切换到" }, self.account_name("B"));
        (a, b)
    }

    fn claude_launch_buttons(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let avail = self.claude_available();
        let only = self.c.account_ui.desktop_only;
        let main_slot = matches!(self.c.current, "A" | "none");
        let (la, lb) = self.claude_button_labels();
        let ctx = ui.ctx().clone();
        if !only && !self.c.desktop.running && button(ui, &p, &lb, false, avail).clicked() { self.spawn_claude(&ctx, "switch", Some("B")); }
        if button(ui, &p, &la, true, avail && (!only || main_slot)).clicked() {
            if only { self.spawn_claude(&ctx, "launch-desktop", None) } else { self.spawn_claude(&ctx, "switch", Some("A")) }
        }
    }

    fn current_account_text(&self) -> String {
        match self.c.current {
            "none" if !self.c.account_ui.desktop_only => "尚未保存账号".into(),
            "none" => self.account_name("A"),
            id => self.account_name(id),
        }
    }

    fn runtime_text(&self) -> String {
        if self.c.desktop.running { if self.c.guard.mode == "protecting" { "正在运行，受保护".into() } else { "正在运行，未经 Gatekeeper 启动".into() } }
        else if self.c.desktop.unknown { "无法确认是否在运行".into() } else { "未运行".into() }
    }

    fn guard_text(&self) -> (&'static str, Tone) {
        if self.c.guard.ready { ("已开启", Tone::Ok) } else if self.c.guard.paused { ("已暂停", Tone::Warn) } else { ("未运行", Tone::Warn) }
    }

    fn page_overview(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let busy = self.c.busy.is_some() || self.a.busy.is_some() || self.g.busy.is_some();
        page_header(ui, &p, "总览", "Claude 走主代理；Gemini、Antigravity 和下载浏览器走 Gatekeeper 的机场线路。", |ui| {
            if button(ui, &p, "全部检查", true, !busy).clicked() { self.check_all(&ctx, false); }
        });

        let gap = 16.0;
        let w = ((ui.available_width() - gap) / 2.0).floor();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(Vec2::new(w, 0.0), Layout::top_down(Align::Min), |ui| {
                card(ui, &p, |ui| {
                    let (st, tone, pulse) = self.claude_status();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Claude").font(bold(18.0)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| chip(ui, &p, &st, tone, pulse));
                    });
                    ui.add_space(4.0);
                    let guard = self.guard_text();
                    for (k, v) in [("当前账号", self.current_account_text()), ("桌面版", self.runtime_text()), ("断线保护", guard.0.to_string()),
                                   ("代理", self.c.check.as_ref().and_then(|c| c.proxy.clone()).unwrap_or_else(|| "未确认".into()))] {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(k).font(reg(13.0)).color(p.text2));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.add(egui::Label::new(RichText::new(v).font(reg(13.0))).truncate()); });
                        });
                    }
                    if let Some(c) = &self.c.check {
                        ui.add_space(2.0);
                        result_bar(ui, &p, c.count(Code::Ok), c.count(Code::Warn), c.count(Code::Fail));
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if button(ui, &p, "详情", false, true).clicked() { self.page = Page::Claude; }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.claude_launch_buttons(ui));
                    });
                });
            });
            ui.allocate_ui_with_layout(Vec2::new(w, 0.0), Layout::top_down(Align::Min), |ui| {
                card(ui, &p, |ui| {
                    let (st, tone, pulse) = self.ag_status();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Antigravity").font(bold(18.0)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| chip(ui, &p, &st, tone, pulse));
                    });
                    ui.add_space(4.0);
                    let r = self.a.report.clone();
                    let node = r.as_ref().map(|r| r.node.clone()).unwrap_or_else(|| "尚未检查".into());
                    let ip = r.as_ref().map(|r| r.ip.clone()).unwrap_or_else(|| "尚未检查".into());
                    let proc_text = if self.a.app.running { if self.a.app.protected { "受保护运行".to_string() } else { "运行中（未带专用代理）".into() } } else { "未运行".into() };
                    for (k, v) in [("专用节点", node), ("出口 IP", ip), ("进程", proc_text), ("入口", if self.l.mode == v2patch::Mode::Gatekeeper { format!("127.0.0.1:{}", lines::AI_PORT) } else { "127.0.0.1:7891".to_string() })] {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(k).font(reg(13.0)).color(p.text2));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.add(egui::Label::new(RichText::new(v).font(reg(13.0))).truncate()); });
                        });
                    }
                    if let Some(r) = &r {
                        let n = |s: AgState| r.rows.iter().filter(|x| x.state == s).count();
                        ui.add_space(2.0);
                        result_bar(ui, &p, n(AgState::Ok), n(AgState::Warn) + n(AgState::Pending), n(AgState::Fail));
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if button(ui, &p, "详情", false, true).clicked() { self.page = Page::Antigravity; }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.ag_launch_button(ui));
                    });
                });
            });
        });

        self.gemini_strip(ui);
        self.lines_strip(ui);
        if let Some(a) = self.a.alert.clone() { banner(ui, &p, &format!("Antigravity 会话监测警告：{a}"), Tone::Bad); }
        self.mascot_card(ui, 132.0);
    }

    fn ag_launch_button(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let label = if self.a.app.running && self.a.app.protected { "正在受保护运行" } else { "检查并启动" };
        let enabled = self.a.busy.is_none() && !(self.a.app.running && self.a.app.protected);
        if button(ui, &p, label, true, enabled).clicked() { self.spawn_ag_check(&ctx, true); }
    }

    fn page_claude(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let busy = self.c.busy.is_some();
        page_header(ui, &p, "Claude", "账号存档切换、环境检查与断线保护。", |ui| {
            self.claude_launch_buttons(ui);
            if button(ui, &p, "检查环境", false, !busy).on_hover_text("检查环境并适配 Claude 版本；需要更新规则时会请求管理员权限。Claude 运行时不改规则。").clicked() {
                self.spawn_claude(&ctx, "check-and-adapt", None);
            }
        });
        self.mascot_card(ui, 150.0);
        banner(ui, &p, &self.c.banner.clone(), Tone::Info);

        let check = self.c.check.clone();
        let (passed, warned, failed) = check.as_ref().map(|c| (c.count(Code::Ok), c.count(Code::Warn), c.count(Code::Fail))).unwrap_or((0, 0, 0));
        let guard = self.guard_text();
        tiles_row(ui, vec![
            ("当前账号".into(), self.current_account_text(), self.runtime_text(), Tone::Info),
            ("检查结果".into(), check.as_ref().map(|_| format!("{passed} / {} 通过", claude::CHECK_NAMES.len())).unwrap_or_else(|| "尚未检查".into()),
                check.as_ref().map(|_| format!("{warned} 项提示 · {failed} 项失败")).unwrap_or_default(),
                if check.is_none() { Tone::Info } else if failed > 0 { Tone::Bad } else if warned > 0 { Tone::Warn } else { Tone::Ok }),
            ("代理".into(), check.as_ref().and_then(|c| c.proxy.clone()).unwrap_or_else(|| "未确认".into()), format!("审计客户端：{}", provider_label(&self.c.provider)), Tone::Info),
            ("断线保护".into(), guard.0.into(), if self.c.guard.mode == "protecting" { format!("正在保护 {} 个进程", self.c.guard.managed) } else { "待命".into() }, guard.1),
        ], &p);

        card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("检查项目").font(bold(16.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, &p, "检查记录", false, true).clicked() {
                        let f = paths::base().join("last-check.txt");
                        if f.exists() { procs::open_in_notepad(&f) } else { self.c.banner = "还没有检查记录，请先检查环境。".into(); }
                    }
                });
            });
            ui.add_space(4.0);
            let rows = check.as_ref().map(|c| c.rows.clone()).unwrap_or_else(claude::pending_rows);
            let n = rows.len();
            for (i, r) in rows.iter().enumerate() {
                let t = if busy && check.is_none() { None } else { code_tone(r.code) };
                check_line(ui, &p, claude::label(r.name), &r.detail, t, badge_text(t));
                if i + 1 < n { divider(ui, &p); }
            }
        });

        card(ui, &p, |ui| {
            ui.label(RichText::new("账号与保护").font(bold(16.0)));
            ui.add_space(2.0);
            let snaps = if self.c.account_ui.desktop_only { vec!["A"] } else { vec!["A", "B"] };
            let snap_text = snaps.iter().enumerate().map(|(i, id)| match &self.c.snapshots[i] { Some(t) => format!("{}：{} 保存", self.account_name(id), t), None => format!("{}：还没有存档", self.account_name(id)) }).collect::<Vec<_>>().join("　·　");
            setting_row(ui, &p, "账号存档", &snap_text, |ui| {
                if button(ui, &p, "打开文件夹", false, true).clicked() { procs::open_path(&paths::base().join("accounts")); }
                if button(ui, &p, "改名", false, !busy).clicked() {
                    let id = if self.c.current == "B" { "B" } else { "A" };
                    self.dialog = Some(Dialog::Rename { id, text: self.account_name(id) });
                }
            });
            divider(ui, &p);
            let only = self.c.account_ui.desktop_only;
            setting_row(ui, &p, "只用一个账号", "主页只保留启动按钮，不再切换或恢复存档；备用账号的存档会保留。", |ui| {
                if switch(ui, &p, only, !busy) {
                    if only { self.run_act(&ctx, Act::DesktopOnly(false)); }
                    else {
                        self.dialog = Some(Dialog::Confirm { title: "只用一个账号".into(), body: "主页将只保留启动按钮，不再切换或恢复存档。备用账号的存档会保留，随时可以关掉这个选项。要开启吗？".into(), yes: "开启".into(), act: Act::DesktopOnly(true) });
                    }
                }
            });
            divider(ui, &p);
            let ready = self.c.guard.ready;
            setting_row(ui, &p, "断线保护", "代理、隧道或必要路由失效时，结束由 Gatekeeper 启动的 Claude 会话。", |ui| {
                if switch(ui, &p, ready, !busy) {
                    if ready { self.spawn_claude(&ctx, "guard-off", None); }
                    else {
                        self.dialog = Some(Dialog::Confirm { title: "开启断线保护".into(),
                            body: "断线保护只管理由 Gatekeeper 启动的 Claude 会话，并绑定启动时使用的代理客户端。代理、隧道或必要路由失效时，会结束这个会话。应用代理模式还需要先配置防直连。更换代理客户端前请先退出 Claude。要开启吗？".into(),
                            yes: "开启".into(), act: Act::Core("guard-on", None) });
                    }
                }
            });
            divider(ui, &p);
            let fw = check.as_ref().and_then(|c| c.protection_info.clone()).unwrap_or_else(|| "禁止 Claude 主程序绕过代理直接联网；可能弹出管理员确认。".into());
            setting_row(ui, &p, "防直连", &fw, |ui| {
                if button(ui, &p, "配置", false, !busy).clicked() {
                    if self.c.desktop.running || self.c.desktop.unknown { self.c.banner = "请先退出 Claude，再配置防直连。".into(); }
                    else {
                        self.dialog = Some(Dialog::Confirm { title: "防直连".into(), body: "为当前 Claude 主程序添加或更新防火墙规则：禁止它绕过代理直接联网。只管理 Gatekeeper 自己的规则，可能会弹出管理员确认。要继续吗？".into(), yes: "继续".into(), act: Act::Core("firewall-enable", None) });
                    }
                }
            });
        });
    }

    fn page_ag(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let busy = self.a.busy.is_some();
        page_header(ui, &p, "Antigravity", "ikuuu 专用入口 127.0.0.1:7891 · 与 Claude 线路双线隔离。", |ui| {
            self.ag_launch_button(ui);
            if button(ui, &p, "只检查", false, !busy).clicked() { self.spawn_ag_check(&ctx, false); }
        });
        let (st, tone, pulse) = self.ag_status();
        ui.horizontal(|ui| { chip(ui, &p, &st, tone, pulse); ui.label(RichText::new(self.a.app.detail.clone()).font(reg(13.0)).color(p.text2)); });
        if let Some(a) = self.a.alert.clone() { banner(ui, &p, &format!("会话监测警告：{a}。Gatekeeper 不会强制关闭 Antigravity，请确认 v2rayN 状态。"), Tone::Bad); }
        banner(ui, &p, &self.a.banner.clone(), Tone::Info);

        let r = self.a.report.clone();
        let bg = r.as_ref().map(|r| r.bodyguard_mode.clone()).unwrap_or_default();
        tiles_row(ui, vec![
            ("专用节点".into(), r.as_ref().map(|r| r.node.clone()).unwrap_or_else(|| "尚未检查".into()), "ikuuu · 127.0.0.1:7891".into(), Tone::Info),
            ("出口 IP".into(), r.as_ref().map(|r| r.ip.clone()).unwrap_or_else(|| "尚未检查".into()), "仅限 7891 专用通道探测".into(), Tone::Info),
            ("Claude 协同".into(), if r.is_none() { "待核验".into() } else { ag::bodyguard_note(&bg).replace("Claude ", "") }, "Claude 走主代理，互不影响".into(),
                if bg == "protecting" || bg == "standby" { Tone::Ok } else { Tone::Warn }),
            ("进程".into(), if self.a.app.running { if self.a.app.protected { format!("受保护 · PID {}", self.a.app.main_pid) } else { "未带专用代理".into() } } else { "未运行".into() },
                if self.a.monitoring { "后台每 15 秒核验".into() } else { "未监测".into() },
                if self.a.app.running && !self.a.app.protected { Tone::Warn } else { Tone::Info }),
        ], &p);

        card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("检查项目").font(bold(16.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(r) = &r { ui.label(RichText::new(format!("检查于 {}", r.checked)).font(reg(12.0)).color(p.text3)); }
                });
            });
            ui.add_space(4.0);
            match &r {
                Some(r) => {
                    let n = r.rows.len();
                    for (i, row) in r.rows.iter().enumerate() {
                        let t = ag_tone(row.state);
                        check_line(ui, &p, &row.name, &row.detail, t, badge_text(t));
                        if i + 1 < n { divider(ui, &p); }
                    }
                }
                None => {
                    for (i, n) in ["程序位置", "专用节点", "入口与 Claude 保护", "登录接口", "模型接口", "出口 IP", "Antigravity 进程"].iter().enumerate() {
                        check_line(ui, &p, n, if busy { "正在检查…" } else { "尚未检查" }, None, "等待");
                        if i < 6 { divider(ui, &p); }
                    }
                }
            }
        });
        ui.label(RichText::new("只向 Antigravity 子进程注入代理参数，不修改系统代理、不切换节点、不接触 Claude 路由；连通性通过不代表账号资格。")
            .font(reg(12.0)).color(p.text3));
    }

    fn gm_status(&self) -> (String, Tone, bool) {
        if let Some(t) = self.g.busy { return (format!("正在检查 · {} 秒", t.elapsed().as_secs()), Tone::Info, true); }
        match &self.g.report {
            None => ("尚未检查".into(), Tone::Info, false),
            Some(r) => {
                let tone = if r.ready && r.rows.iter().all(|x| x.state == AgState::Ok) { Tone::Ok } else if r.ready { Tone::Warn } else { Tone::Bad };
                (r.summary.clone(), tone, false)
            }
        }
    }

    fn gemini_open_button(&mut self, ui: &mut egui::Ui, primary: bool) {
        let p = self.pal;
        if button(ui, &p, "打开 Gemini", primary, true).clicked() {
            let blocked = self.g.report.as_ref().map(|r| !r.ready && r.region != "未知").unwrap_or(false);
            match gemini::open() {
                Ok(()) => self.g.banner = if blocked { "已在默认浏览器打开。当前出口地区不受支持，页面可能提示无法使用。".into() } else { "已在默认浏览器打开 Gemini。".into() },
                Err(e) => self.g.banner = e,
            }
        }
    }

    /// Compact full-width Gemini card on the overview.
    fn gemini_strip(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let (st, tone, pulse) = self.gm_status();
        let r = self.g.report.clone();
        card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Gemini").font(bold(18.0)));
                chip(ui, &p, &st, tone, pulse);
                ui.add_space(8.0);
                for (k, v) in [("节点", r.as_ref().map(|r| r.node.clone())), ("出口", r.as_ref().map(|r| r.region.clone()))] {
                    ui.label(RichText::new(k).font(reg(13.0)).color(p.text2));
                    ui.label(RichText::new(v.unwrap_or_else(|| "尚未检查".into())).font(reg(13.0)));
                    ui.add_space(6.0);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.gemini_open_button(ui, true);
                    if button(ui, &p, "详情", false, true).clicked() { self.page = Page::Gemini; }
                    if button(ui, &p, "检查", false, self.g.busy.is_none()).clicked() { self.spawn_gm_check(&ctx); }
                });
            });
        });
    }

    fn page_gemini(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let busy = self.g.busy.is_some();
        page_header(ui, &p, "Gemini", "Google 登录、人机验证和 Gemini 走同一条机场线路时才能正常发送。对所有浏览器生效。", |ui| {
            self.gemini_open_button(ui, true);
            if button(ui, &p, "检查", false, !busy).clicked() { self.spawn_gm_check(&ctx); }
        });
        let (st, tone, pulse) = self.gm_status();
        ui.horizontal(|ui| { chip(ui, &p, &st, tone, pulse); ui.label(RichText::new("Gemini 按出口 IP 判断地区，香港和中国大陆不受支持。").font(reg(13.0)).color(p.text2)); });
        banner(ui, &p, &self.g.banner.clone(), Tone::Info);
        let r = self.g.report.clone();
        if r.as_ref().map(|r| r.split).unwrap_or(false) {
            banner(ui, &p, "现在 Google 登录和人机验证走 VPS 的美国出口，Gemini 走 ikuuu，两个出口不一致，所以能打开却发不出消息。到“线路”页把 v2rayN 接入 AI 线路即可修复。", Tone::Warn);
            if button(ui, &p, "去线路页", true, true).clicked() { self.page = Page::Lines; }
        }
        let region_tone = match &r {
            Some(r) if r.rows.iter().any(|x| x.name == "出口地区" && x.state == AgState::Fail) => Tone::Bad,
            Some(r) if r.region != "尚未检查" && r.region != "未知" => Tone::Ok,
            _ => Tone::Info,
        };
        tiles_row(ui, vec![
            ("专用节点".into(), r.as_ref().map(|r| r.node.clone()).unwrap_or_else(|| "尚未检查".into()), "与 Antigravity 共用".into(), Tone::Info),
            ("出口地区".into(), r.as_ref().map(|r| r.region.clone()).unwrap_or_else(|| "尚未检查".into()), "决定 Gemini 能否使用".into(), region_tone),
            ("出口 IP".into(), r.as_ref().map(|r| r.ip.clone()).unwrap_or_else(|| "尚未检查".into()), "专用节点的出口".into(), Tone::Info),
        ], &p);
        card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("检查项目").font(bold(16.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(r) = &r { ui.label(RichText::new(format!("检查于 {}", r.checked)).font(reg(12.0)).color(p.text3)); }
                });
            });
            ui.add_space(4.0);
            let rows: Vec<(String, String, Option<Tone>)> = match &r {
                Some(r) => r.rows.iter().map(|x| (x.name.clone(), x.detail.clone(), ag_tone(x.state))).collect(),
                None => ["分流规则", "Google 同出口", "出口地区", "网页连通"].iter().map(|n| (n.to_string(), if busy { "正在检查…".to_string() } else { "尚未检查".to_string() }, None)).collect(),
            };
            let n = rows.len();
            for (i, (name, detail, t)) in rows.iter().enumerate() {
                check_line(ui, &p, name, detail, *t, badge_text(*t));
                if i + 1 < n { divider(ui, &p); }
            }
        });
        ui.label(RichText::new("Gatekeeper 不改浏览器设置，也不读取 Google 账号；能访问不代表账号一定可用。").font(reg(12.0)).color(p.text3));
    }

    fn ln_status(&self) -> (String, Tone) {
        if let Some((_, t)) = self.l.busy { return (format!("正在处理 · {} 秒", t.elapsed().as_secs()), Tone::Info); }
        match &self.l.status {
            None => ("检查中".into(), Tone::Info),
            Some(s) if !s.running => ("线路内核未运行".into(), Tone::Bad),
            Some(_) if self.l.mode != v2patch::Mode::Gatekeeper => ("运行中 · v2rayN 尚未接入".into(), Tone::Warn),
            Some(_) => ("运行中".into(), Tone::Ok),
        }
    }

    fn open_download_edge(&mut self) {
        match lines::open_download_edge() {
            Ok(()) => self.l.banner = (format!("已打开下载浏览器，走下载线路。文件默认存到 {}。", lines::downloads_dir().display()), Tone::Ok),
            Err(e) => self.l.banner = (e, Tone::Bad),
        }
    }

    /// Compact full-width lines card on the overview.
    fn lines_strip(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let (st, tone) = self.ln_status();
        let s = self.l.status.clone().unwrap_or_default();
        card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("线路").font(bold(18.0)));
                chip(ui, &p, &st, tone, self.l.busy.is_some());
                ui.add_space(8.0);
                for (k, v) in [("AI", &s.ai.node), ("下载", &s.dl.node)] {
                    ui.label(RichText::new(k).font(reg(13.0)).color(p.text2));
                    let v = if v.is_empty() { "—".to_string() } else { nice(v) };
                    ui.add(egui::Label::new(RichText::new(v).font(reg(13.0))).truncate());
                    ui.add_space(6.0);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, &p, "下载浏览器", false, s.running).clicked() { self.open_download_edge(); self.page = Page::Lines; }
                    if button(ui, &p, "详情", false, true).clicked() { self.page = Page::Lines; }
                });
            });
        });
    }

    fn page_lines(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        if self.l.status.is_none() && !self.l.refreshing { self.spawn_ln_refresh(&ctx, true); }
        let busy = self.l.busy.is_some();
        let refreshing = self.l.refreshing;
        page_header(ui, &p, "线路", "Gatekeeper 自己的机场线路。走机场，不占 VPS 流量；换节点、换订阅都不会重启 v2rayN。", |ui| {
            if button(ui, &p, "刷新", false, !refreshing).clicked() { self.spawn_ln_refresh(&ctx, true); }
            let task_ok = self.l.status.as_ref().map(|s| s.task != "未安装").unwrap_or(false);
            if button(ui, &p, "重启内核", false, task_ok && !busy).clicked() {
                self.spawn_ln(&ctx, "restart", || {
                    lines::restart_task()?;
                    for _ in 0..30 {
                        if lines::port_open(lines::AI_PORT) { return Ok("线路内核已重启。".into()); }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    Err(format!("线路内核 15 秒内没有起来。日志：{}", lines::core_dir().join("daemon.log").display()))
                });
            }
        });
        let (st, tone) = self.ln_status();
        ui.horizontal(|ui| { chip(ui, &p, &st, tone, busy || refreshing); });
        let (bt, btone) = self.l.banner.clone();
        banner(ui, &p, &bt, btone);

        let s = self.l.status.clone().unwrap_or_default();
        if self.l.status.is_some() && !s.running {
            card(ui, &p, |ui| {
                ui.label(RichText::new("线路内核没有运行").font(bold(16.0)));
                ui.add(egui::Label::new(RichText::new(format!("开机自启任务：{}。启动后会注册为登录时自动运行（普通权限，不弹管理员确认）。v2rayN 接入 AI 线路后，它不运行时所有浏览器都打不开 Google。", s.task)).font(reg(13.0)).color(p.text2)).wrap());
                ui.horizontal(|ui| {
                    if button(ui, &p, "启动线路内核", true, !busy).clicked() {
                        self.spawn_ln(&ctx, "start", || {
                            lines::install_task()?;
                            for _ in 0..30 {
                                if lines::port_open(lines::AI_PORT) { return Ok("线路内核已启动，并设为登录时自动运行。".into()); }
                                std::thread::sleep(Duration::from_millis(500));
                            }
                            Err(format!("计划任务已注册，但线路内核 15 秒内没有起来。日志：{}", lines::core_dir().join("daemon.log").display()))
                        });
                    }
                });
            });
        }

        let ex = |e: &Option<Result<lines::Exit, String>>, ai: bool| -> (String, String, Tone) {
            match e {
                None => ("尚未检查".into(), String::new(), Tone::Info),
                Some(Err(x)) => ("未取得".into(), x.clone(), Tone::Warn),
                Some(Ok(x)) if x.country.is_empty() => (x.ip.clone(), "地区未知".into(), Tone::Info),
                Some(Ok(x)) => {
                    let ok = !ai || gemini::region_supported(&x.country);
                    (gemini::region_name(&x.country), x.ip.clone(), if ok { Tone::Ok } else { Tone::Bad })
                }
            }
        };
        let (ar, aip, at) = ex(&self.l.exit_ai, true);
        let (dr, dip, dt) = ex(&self.l.exit_dl, false);
        let core = if s.running { "运行中" } else if self.l.status.is_some() { "未运行" } else { "检查中" };
        tiles_row(ui, vec![
            ("线路内核".into(), core.into(), format!("开机自启：{}", if s.task.is_empty() { "—" } else { &s.task }), if s.running { Tone::Ok } else if self.l.status.is_some() { Tone::Bad } else { Tone::Info }),
            ("AI 出口".into(), ar, aip, at),
            ("下载出口".into(), dr, dip, dt),
        ], &p);

        self.line_card(ui, "AI");
        self.line_card(ui, "DL");
        self.subs_card(ui);
        self.v2_card(ui);
        ui.label(RichText::new(format!("线路内核只监听本机 127.0.0.1，控制接口带随机密钥；订阅地址和节点只保存在 {}。", lines::root().join("lines").display())).font(reg(12.0)).color(p.text3));
    }

    fn line_card(&mut self, ui: &mut egui::Ui, group: &'static str) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let s = self.l.status.clone().unwrap_or_default();
        let busy = self.l.busy.is_some();
        let ai = group == "AI";
        let (line, title, port, auto, auto_label, note) = if ai {
            (s.ai.clone(), "AI 线路", lines::AI_PORT, lines::AUTO_AI, "自动（最快的日本节点）",
             "所有浏览器的 Google、Gemini 和 Antigravity 走这里。只列出 Gemini 支持的地区；保持同一个出口，Gemini 才能稳定发送。")
        } else {
            (s.dl.clone(), "下载线路", lines::DL_PORT, lines::AUTO_DL, "自动（最快的 IEPL 节点）",
             "下载浏览器走这里，适合数据集、安装包等大文件。AI 网站在这条线路上会被拒绝。其他下载工具可以设代理 127.0.0.1:18391（HTTP 或 SOCKS5）。")
        };
        let shown = |n: &str| if n == auto { auto_label.to_string() } else { nice(n) };
        card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).font(bold(16.0)));
                ui.label(RichText::new(format!("127.0.0.1:{port}")).font(reg(12.5)).color(p.text3));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !ai {
                        if button(ui, &p, "打开下载浏览器", true, s.running).clicked() { self.open_download_edge(); }
                        if button(ui, &p, "下载文件夹", false, true).clicked() { let d = lines::downloads_dir(); let _ = std::fs::create_dir_all(&d); procs::open_path(&d); }
                    }
                    if button(ui, &p, "测速", false, s.running && !busy).clicked() { self.spawn_ln_test(&ctx, group); }
                    if button(ui, &p, "智能选择", ai, s.running && !busy).clicked() {
                        self.spawn_ln(&ctx, if ai { "smart-ai" } else { "smart-dl" }, move || lines::smart(group).map(|n| format!("已交给自动选择，目前最快：{n}")));
                    }
                });
            });
            ui.add(egui::Label::new(RichText::new(note).font(reg(12.5)).color(p.text2)).wrap());
            let mut pick: Option<String> = None;
            ui.horizontal(|ui| {
                ui.label(RichText::new("节点").font(reg(13.0)).color(p.text2));
                let sel = if line.selected.is_empty() { "—".to_string() } else { shown(&line.selected) };
                let tested = &self.l.tested;
                ui.add_enabled_ui(s.running && !busy, |ui| {
                    egui::ComboBox::from_id_salt(("gk-node", group)).width((ui.available_width() - 8.0).min(560.0)).selected_text(sel).show_ui(ui, |ui| {
                        for m in &line.members {
                            let d = tested.get(&m.name).copied().flatten().or(m.delay);
                            let label = match d { Some(ms) => format!("{}    {ms} ms", shown(&m.name)), None => shown(&m.name) };
                            if ui.selectable_label(m.name == line.selected, label).clicked() { pick = Some(m.name.clone()); }
                        }
                    });
                });
            });
            if !line.node.is_empty() && line.node != line.selected {
                ui.label(RichText::new(format!("自动选择当前使用：{}", nice(&line.node))).font(reg(12.5)).color(p.text3));
            }
            if let Some(n) = pick {
                if n != line.selected { self.spawn_ln(&ctx, "select", move || lines::select(group, &n).map(|_| format!("已切换到 {n}"))); }
            }
        });
    }

    fn subs_card(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let s = self.l.status.clone().unwrap_or_default();
        let busy = self.l.busy.is_some();
        card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("订阅").font(bold(16.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, &p, "更新全部订阅", false, s.running && !busy).clicked() {
                        self.spawn_ln(&ctx, "update", || lines::update_providers().map(|n| format!("已更新 {n} 个订阅。")));
                    }
                });
            });
            ui.label(RichText::new("关掉的订阅不参与选节点。一个订阅过期了，关掉它，换另一个即可。").font(reg(12.5)).color(p.text2));
            for pv in &s.providers {
                divider(ui, &p);
                let sub = format!("{} 个节点{}{}", pv.nodes, if pv.updated.is_empty() { String::new() } else { format!(" · 更新于 {}", pv.updated) }, if pv.has_url { "" } else { " · 没有订阅地址，只用缓存节点" });
                setting_row(ui, &p, &pv.name, &sub, |ui| {
                    if button(ui, &p, "删除", false, !busy).clicked() {
                        self.dialog = Some(Dialog::Confirm {
                            title: format!("删除订阅“{}”？", pv.name),
                            body: "只删除 Gatekeeper 里的这条订阅和它的节点缓存，不影响机场账号，也不影响 v2rayN。".into(),
                            yes: "删除".into(), act: Act::RemoveSub(pv.name.clone()),
                        });
                    }
                    if switch(ui, &p, pv.enabled, !busy) {
                        let (n, on) = (pv.name.clone(), !pv.enabled);
                        self.spawn_ln(&ctx, "toggle", move || lines::set_provider_enabled(&n, on).map(|_| format!("已{}订阅“{n}”。", if on { "启用" } else { "停用" })));
                    }
                });
            }
            divider(ui, &p);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.l.add_name).hint_text("名称").desired_width(110.0).margin(Margin::symmetric(8, 6)));
                ui.add(egui::TextEdit::singleline(&mut self.l.add_url).hint_text("订阅地址 https://…").password(true).desired_width((ui.available_width() - 90.0).max(160.0)).margin(Margin::symmetric(8, 6)));
                if button(ui, &p, "添加", false, !busy && !self.l.add_url.trim().is_empty()).clicked() {
                    let (n, u) = (std::mem::take(&mut self.l.add_name), std::mem::take(&mut self.l.add_url));
                    self.spawn_ln(&ctx, "add", move || lines::add_provider(&n, &u).map(|_| "已添加订阅。稍后点“更新全部订阅”拉取节点。".into()));
                }
            });
        });
    }

    fn v2_card(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let busy = self.l.busy.is_some();
        let refreshing = self.l.refreshing;
        let undo = |me: &mut Self| {
            me.dialog = Some(Dialog::Confirm {
                title: "写回旧的分流方式？".into(),
                body: "会把切换前备份里的路由写回 v2rayN，并删掉 Gatekeeper-AI 节点。之后在 v2rayN 里点“重启服务”生效（重启前先退出 Claude）。".into(),
                yes: "写回".into(), act: Act::Rollback,
            });
        };
        card(ui, &p, |ui| {
            if self.l.mode == v2patch::Mode::Gatekeeper {
                ui.label(RichText::new("v2rayN 已接入 AI 线路").font(bold(16.0)));
                ui.add(egui::Label::new(RichText::new("所有程序的 Google 流量（每个浏览器里的 Gemini 都算）走 AI 线路，登录和聊天同一个出口。Claude 桌面版仍走原来的线路，受保镖保护。").font(reg(13.0)).color(p.text2)).wrap());
                match &self.l.health {
                    None => check_line(ui, &p, "Claude 保护核验", "正在核验…", None, "等待"),
                    Some((true, d)) => check_line(ui, &p, "Claude 保护核验", d, Some(Tone::Ok), "通过"),
                    Some((false, d)) => check_line(ui, &p, "Claude 保护核验", &format!("{d}。可以点“写回旧路由”，再在 v2rayN 里重启服务。"), Some(Tone::Bad), "失败"),
                }
                for t in &self.l.patch_log { ui.label(RichText::new(format!("· {t}")).font(reg(12.5)).color(p.text2)); }
                divider(ui, &p);
                setting_row(ui, &p, "写回旧的分流方式", "用切换前的备份，不会动 v2rayN 的其他设置。", |ui| {
                    if button(ui, &p, "写回旧路由", false, !busy).clicked() { undo(self); }
                    if button(ui, &p, "重新核验", false, !refreshing).clicked() { self.l.health = None; self.spawn_ln_refresh(&ctx, false); }
                });
                return;
            }
            if self.l.pending {
                ui.label(RichText::new("已写入 v2rayN，等待重启服务生效").font(bold(16.0)));
                ui.add(egui::Label::new(RichText::new("Gatekeeper 不会替你启动或关闭 v2rayN。按你平时的方式操作：").font(reg(13.0)).color(p.text2)).wrap());
                for (i, t) in ["退出 Claude（v2rayN 内核一重启，保镖就会关闭 Claude）", "在 v2rayN 里点“重启服务”，或者像平时一样退出再打开 v2rayN（TUN 照常开着）", "回到这里点“重新检查”，核验通过后从 Gatekeeper 启动 Claude"].iter().enumerate() {
                    ui.label(RichText::new(format!("{}. {t}", i + 1)).font(reg(13.0)));
                }
                for t in &self.l.patch_log { ui.label(RichText::new(format!("· {t}")).font(reg(12.5)).color(p.text2)); }
                ui.horizontal(|ui| {
                    if button(ui, &p, "重新检查", true, !refreshing).clicked() { self.spawn_ln_refresh(&ctx, true); }
                    if button(ui, &p, "撤销", false, !busy).clicked() { undo(self); }
                });
                return;
            }
            ui.label(RichText::new("让每个浏览器里的 Gemini 都能发送").font(bold(16.0)));
            ui.add(egui::Label::new(RichText::new("现在 v2rayN 只把 gemini.google.com 分到 ikuuu，Google 登录和人机验证仍走 VPS 的美国出口，出口不一致，Gemini 能打开却发不出消息。切换后，v2rayN 把 Google 全家和 Antigravity 交给 AI 线路。Claude 桌面版仍走原来的线路，7891 入口保留不动。").font(reg(13.0)).color(p.text2)).wrap());
            ui.add(egui::Label::new(RichText::new("这一步只改 v2rayN 的路由数据（先备份），不启动、不关闭 v2rayN，现在点也不影响正在运行的 Claude。之后由你在 v2rayN 里重启服务让它生效。").font(reg(13.0)).color(p.text2)).wrap());
            divider(ui, &p);
            let blockers: Vec<String> = self.l.blockers.clone();
            if blockers.is_empty() {
                check_line(ui, &p, "可以切换", "线路内核在运行。", Some(Tone::Ok), "就绪");
            } else {
                for b in &blockers { check_line(ui, &p, b, "", Some(Tone::Warn), "待处理"); }
            }
            for t in &self.l.patch_log { ui.label(RichText::new(format!("· {t}")).font(reg(12.5)).color(p.text2)); }
            ui.horizontal(|ui| {
                if button(ui, &p, "写入新路由", true, blockers.is_empty() && !busy).clicked() {
                    self.dialog = Some(Dialog::Confirm {
                        title: "把新路由写入 v2rayN？".into(),
                        body: "会先备份，再修改 v2rayN 的路由数据，不会启动或关闭 v2rayN。之后退出 Claude，在 v2rayN 里点“重启服务”即可生效。".into(),
                        yes: "写入".into(), act: Act::Patch,
                    });
                }
                if button(ui, &p, "重新检查", false, !refreshing).clicked() { self.spawn_ln_refresh(&ctx, false); }
            });
        });
    }

    fn page_settings(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let busy = self.c.busy.is_some();
        page_header(ui, &p, "设置", "偏好、代理客户端与诊断。", |_| {});

        card(ui, &p, |ui| {
            ui.label(RichText::new("通用").font(bold(16.0)));
            setting_row(ui, &p, "打开时自动检查", "启动 Gatekeeper 时对两条线路各做一次只读检查。", |ui| {
                if switch(ui, &p, self.auto_check, true) { self.auto_check = !self.auto_check; self.save_settings(); }
            });
        });

        card(ui, &p, |ui| {
            ui.label(RichText::new("Claude").font(bold(16.0)));
            setting_row(ui, &p, "代理客户端", "检查时按这个客户端审计 TUN、路由和 DNS。更换前请先退出 Claude。", |ui| {
                for (key, label) in [("flclash", "FlClash"), ("v2rayN", "v2rayN"), ("clash", "Clash"), ("auto", "自动")] {
                    let sel = self.c.provider == key;
                    if button(ui, &p, label, sel, !busy).clicked() && !sel {
                        if self.c.desktop.running || self.c.desktop.unknown { self.c.banner = "请先退出 Claude，再更换代理客户端。当前会话的保护保持不变。".into(); self.page = Page::Claude; }
                        else if let Err(e) = claude::set_proxy_provider(key) { self.c.banner = format!("没有保存：{e}"); }
                        else { self.c.provider = key.into(); self.spawn_claude(&ctx, "checkdetail", None); }
                    }
                }
            });
            divider(ui, &p);
            setting_row(ui, &p, "修复网络", "重新核对代理与路由设置。需要先完全退出 Claude 桌面版。", |ui| {
                if button(ui, &p, "修复", false, !busy).clicked() { self.page = Page::Claude; self.spawn_claude(&ctx, "fix", None); }
            });
            divider(ui, &p);
            setting_row(ui, &p, "导出诊断报告", "只包含白名单内的检查结果，IP 与本地路径已脱敏。", |ui| {
                if button(ui, &p, "导出", false, !busy).clicked() { self.page = Page::Claude; self.spawn_claude(&ctx, "export-report", None); }
                if button(ui, &p, "打开报告文件夹", false, true).clicked() {
                    let d = paths::base().join("reports"); let _ = std::fs::create_dir_all(&d); procs::open_path(&d);
                }
            });
        });

        card(ui, &p, |ui| {
            ui.label(RichText::new("Antigravity").font(bold(16.0)));
            setting_row(ui, &p, "事件日志", "启动、监测警告与恢复记录。", |ui| {
                if button(ui, &p, "打开", false, true).clicked() {
                    let f = paths::antigravity_dir().join("events.log");
                    if !f.exists() { let _ = std::fs::write(&f, ""); }
                    procs::open_in_notepad(&f);
                }
            });
            divider(ui, &p);
            setting_row(ui, &p, "v2rayN 配置", &ag::resolve_config_path().display().to_string(), |_| {});
        });

        card(ui, &p, |ui| {
            ui.label(RichText::new("关于").font(bold(16.0)));
            setting_row(ui, &p, &format!("Gatekeeper {VERSION}"), &format!("程序与脚本：{}", paths::base().display()), |ui| {
                if button(ui, &p, "打开", false, true).clicked() { procs::open_path(&paths::base()); }
            });
            divider(ui, &p);
            setting_row(ui, &p, "大文件目录", &format!("{}（账号存档、线路内核、下载浏览器、下载文件、备份，放在 D 盘少占 C 盘）", paths::data().display()), |ui| {
                if button(ui, &p, "打开", false, true).clicked() { let _ = std::fs::create_dir_all(paths::data()); procs::open_path(&paths::data()); }
            });
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(d) = self.dialog.take() else { return };
        let p = self.pal;
        let mut keep = true;
        let mut run: Option<Act> = None;
        let mut d = d;
        let modal = egui::Modal::new(egui::Id::unique("gk-dialog")).frame(
            egui::Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(22)));
        let resp = modal.show(ctx, |ui| {
            ui.set_width(420.0);
            match &mut d {
                Dialog::Confirm { title, body, yes, act } => {
                    ui.label(RichText::new(title.as_str()).font(bold(18.0)));
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(body.as_str()).font(reg(13.5)).color(p.text2)).wrap());
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, &p, yes, true, true).clicked() { run = Some(act.clone()); keep = false; }
                        if button(ui, &p, "取消", false, true).clicked() { keep = false; }
                    });
                }
                Dialog::Rename { id, text } => {
                    ui.label(RichText::new("修改名称").font(bold(18.0)));
                    ui.label(RichText::new("新的显示名称（最多 16 个字）。只改这里的显示，不影响 Claude 登录和存档。").font(reg(13.0)).color(p.text2));
                    ui.add_space(4.0);
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY).char_limit(32).margin(Margin::symmetric(10, 8)));
                    r.request_focus();
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.add_space(10.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, &p, "保存", true, true).clicked() || enter {
                            match claude::rename(id, text) {
                                Ok(n) => self.c.banner = format!("名称已改为“{n}”。"),
                                Err(e) => self.c.banner = e,
                            }
                            keep = false;
                        }
                        if button(ui, &p, "取消", false, true).clicked() { keep = false; }
                    });
                }
            }
        });
        if resp.should_close() { keep = false; }
        if keep { self.dialog = Some(d); } else { self.poll_local(); }
        if let Some(a) = run { self.run_act(ctx, a); }
    }
}

const MASCOT: [(&str, &[u8]); 5] = [
    ("idle", include_bytes!("../assets/mascot/idle.png")),
    ("scan", include_bytes!("../assets/mascot/scan.png")),
    ("low", include_bytes!("../assets/mascot/low.png")),
    ("medium", include_bytes!("../assets/mascot/medium.png")),
    ("high", include_bytes!("../assets/mascot/high.png")),
];

fn mascot_line(mood: &str) -> &'static str {
    match mood {
        "scan" => "我在逐项核对，稍等一下…",
        "low" => "全部通过，可以放心启动！",
        "medium" => "可以启动，不过有几项提示，看一眼再走。",
        "high" => "有项目没通过，先处理一下吧。",
        _ => "你好，我是检查员。准备好了就点“检查环境”。",
    }
}

impl GkApp {
    fn draw_logo(&mut self, ui: &mut egui::Ui, size: f32) {
        if self.logo.is_none() {
            if let Ok(img) = image::load_from_memory_with_format(include_bytes!("../assets/logo128.png"), image::ImageFormat::Png) {
                let img = img.to_rgba8();
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                self.logo = Some(ui.ctx().load_texture("logo", ci, egui::TextureOptions::LINEAR));
            }
        }
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        if let Some(t) = &self.logo {
            ui.painter().image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
    }

    fn claude_mood(&self) -> &'static str {
        if self.c.busy.is_some() { return "scan"; }
        match self.c.status.1 { Tone::Ok => "low", Tone::Warn => "medium", Tone::Bad => "high", Tone::Info => "idle" }
    }

    fn mascot_texture(&mut self, ctx: &egui::Context, mood: &'static str) -> Option<egui::TextureHandle> {
        if let Some(t) = self.mascot.get(mood) { return Some(t.clone()); }
        let bytes = MASCOT.iter().find(|(m, _)| *m == mood)?.1;
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?.to_rgba8();
        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        let t = ctx.load_texture(format!("mascot-{mood}"), ci, egui::TextureOptions::LINEAR);
        self.mascot.insert(mood, t.clone());
        Some(t)
    }

    /// The inspector: picture plus speech bubble, with a gentle idle bob and a pop on mood change.
    fn mascot_card(&mut self, ui: &mut egui::Ui, height: f32) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let mood = self.claude_mood();
        if mood != self.mood { self.mood = mood; self.mood_since = Instant::now(); }
        let tex = self.mascot_texture(&ctx, mood);
        let t = ui.input(|i| i.time) as f32;
        let since = self.mood_since.elapsed().as_secs_f32();
        card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                let w = height * 280.0 / 321.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
                if let Some(tex) = tex {
                    let speed = if mood == "scan" { 4.0 } else { 1.6 };
                    let bob = (t * speed).sin() * 2.5;
                    let pop = 1.0 - 0.12 * (1.0 - (since / 0.3).min(1.0)).powi(2);
                    let r = egui::Rect::from_center_size(rect.center() + Vec2::new(0.0, bob), rect.size() * pop);
                    let alpha = (since / 0.25).min(1.0);
                    ui.painter().image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(0.35 + 0.65 * alpha));
                }
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.add_space((height / 2.0 - 40.0).max(0.0));
                    let (st, tone, pulse) = self.claude_status();
                    chip(ui, &p, &st, tone, pulse);
                    let bubble_pop = 0.85 + 0.15 * (since / 0.32).min(1.0);
                    egui::Frame::new().fill(p.sunken).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 10 }).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(mascot_line(mood)).font(reg(14.0 * bubble_pop))).wrap());
                        });
                    ui.label(RichText::new(self.claude_hint()).font(reg(12.5)).color(p.text2));
                });
            });
        });
        // Smooth while popping or scanning, a relaxed 15 fps for the idle bob, nothing when unfocused.
        if ctx.input(|i| i.focused) { ctx.request_repaint_after(Duration::from_millis(if since < 0.6 || mood == "scan" { 16 } else { 66 })); }
    }
}

fn provider_label(p: &str) -> &'static str {
    match p { "clash" => "Clash", "v2rayN" => "v2rayN", "flclash" => "FlClash", _ => "自动" }
}

fn result_bar(ui: &mut egui::Ui, p: &Pal, ok: usize, warn: usize, fail: usize) {
    let total = (ok + warn + fail).max(1) as f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), p.sunken);
    let mut x = rect.left();
    for (n, c) in [(ok, p.ok), (warn, p.warn), (fail, p.bad)] {
        if n == 0 { continue; }
        let w = rect.width() * n as f32 / total;
        ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(w, rect.height())), CornerRadius::same(3), c);
        x += w;
    }
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()).join("Fonts");
    let load = |names: &[&str]| names.iter().find_map(|n| std::fs::read(dir.join(n)).ok());
    if let Some(b) = load(&["msyh.ttc", "simsun.ttc"]) {
        fonts.font_data.insert("cjk".into(), egui::FontData::from_owned(b).into());
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "cjk".into());
        fonts.families.get_mut(&FontFamily::Monospace).unwrap().push("cjk".into());
    }
    let mut bold_family = Vec::new();
    if let Some(b) = load(&["msyhbd.ttc"]) {
        fonts.font_data.insert("cjk-bold".into(), egui::FontData::from_owned(b).into());
        bold_family.push("cjk-bold".to_string());
    }
    bold_family.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
    fonts.families.insert(FontFamily::Name("bold".into()), bold_family);
    ctx.set_fonts(fonts);
}

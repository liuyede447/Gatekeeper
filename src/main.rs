#![windows_subsystem = "windows"]

mod antigravity;
mod claude;
mod gemini;
mod lines;
mod paths;
mod procs;
mod ui;
mod v2patch;
mod win;

use eframe::egui;

pub const APP_TITLE: &str = "Gatekeeper";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        // Headless helpers for diagnostics and scripted verification.
        Some("--check-antigravity") => {
            let r = antigravity::inspect();
            antigravity::save(&r);
            win::attach_console();
            println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
            std::process::exit(if r.ready { 0 } else { 2 });
        }
        Some("--check-gemini") => {
            let r = gemini::inspect();
            win::attach_console();
            println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
            std::process::exit(if r.ready { 0 } else { 2 });
        }
        Some("--lines-daemon") => {
            lines::run_daemon();
            return;
        }
        Some("--lines-install") => {
            win::attach_console();
            match lines::install_task() {
                Ok(()) => { println!("GatekeeperLines 已注册并启动"); return; }
                Err(e) => { println!("{e}"); std::process::exit(2); }
            }
        }
        Some("--v2rayn-dryrun") => {
            win::attach_console();
            let path = args.get(1).map(std::path::PathBuf::from).unwrap_or_default();
            match v2patch::dry_run(&path) { Ok(t) => println!("{t}"), Err(e) => { println!("{e}"); std::process::exit(2); } }
            return;
        }
        Some("--v2rayn-write") => {
            // Same as the 线路 page's 写入新路由: back up, write the routes, refresh the bodyguard.
            win::attach_console();
            match v2patch::apply(&|s: &str| println!("{s}")) { Ok(t) => println!("{t}"), Err(e) => { println!("{e}"); std::process::exit(2); } }
            return;
        }
        Some("--lines-status") => {
            let st = lines::status();
            win::attach_console();
            println!("{}", serde_json::to_string_pretty(&st).unwrap_or_default());
            std::process::exit(if st.running { 0 } else { 2 });
        }
        Some("--version") => {
            win::attach_console();
            println!("Gatekeeper {VERSION}");
            return;
        }
        _ => {}
    }

    // One window only: a second launch brings the first one forward.
    let Some(_instance) = win::SingleInstance::acquire("Local\\Gatekeeper.Window") else {
        win::focus_existing(APP_TITLE);
        return;
    };

    // `--page <overview|claude|antigravity|gemini|lines|settings>` and `--theme <light|dark>` open a specific view
    // (used for screenshots); `--no-auto-check` skips the startup check for that run only.
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let launch = ui::LaunchOptions {
        page: flag("--page"),
        theme: flag("--theme"),
        no_auto_check: args.iter().any(|a| a == "--no-auto-check"),
    };

    let icon = egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_TITLE)
            .with_app_id("Local.Gatekeeper")
            .with_icon(std::sync::Arc::new(icon))
            .with_inner_size([1040.0, 700.0])
            .with_min_inner_size([860.0, 580.0]),
        persist_window: false,
        ..Default::default()
    };
    let _ = eframe::run_native(APP_TITLE, options, Box::new(move |cc| Ok(Box::new(ui::GkApp::new(cc, launch)))));
}

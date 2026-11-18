use std::path::PathBuf;

pub fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Users\Default"))
}

pub fn local_appdata() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home().join(r"AppData\Local"))
}

/// Install and data folder. Everything Gatekeeper owns lives here.
/// `GK_BASE` overrides it for tests; before migration the old Claude folder is used.
pub fn base() -> PathBuf {
    if let Some(p) = std::env::var_os("GK_BASE") {
        return PathBuf::from(p);
    }
    let new = home().join(".gatekeeper");
    if new.join("claude-switch.ps1").exists() {
        return new;
    }
    let old = home().join(".claude-switcher");
    if old.join("claude-switch.ps1").exists() {
        return old;
    }
    new
}

/// Bulky data (line core, subscriptions, download browser, downloads, backups) lives on D: to keep
/// C: free. `GK_DATA` overrides it; without a D: drive it falls back to the install folder.
pub fn data() -> PathBuf {
    if let Some(p) = std::env::var_os("GK_DATA") {
        return PathBuf::from(p);
    }
    if std::path::Path::new(r"D:\").exists() {
        return PathBuf::from(r"D:\GatekeeperData");
    }
    base()
}

pub fn antigravity_dir() -> PathBuf {
    let d = base().join("antigravity");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn powershell() -> PathBuf {
    let win = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    win.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

pub fn curl() -> PathBuf {
    let win = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    win.join(r"System32\curl.exe")
}

pub fn read_text(p: &std::path::Path) -> Option<String> {
    let bytes = std::fs::read(p).ok()?;
    let s = String::from_utf8_lossy(&bytes).into_owned();
    Some(s.trim_start_matches('\u{feff}').to_string())
}

pub fn read_json(p: &std::path::Path) -> Option<serde_json::Value> {
    serde_json::from_str(&read_text(p)?).ok()
}

/// Write via temp file + rename so a crash never leaves half a JSON file.
pub fn write_atomic(p: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, text.as_bytes())?;
    std::fs::rename(&tmp, p)
}

pub fn now_hms() -> String {
    let t = local_time();
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}

pub fn now_stamp() -> String {
    let t = local_time();
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

fn local_time() -> windows_sys::Win32::Foundation::SYSTEMTIME {
    unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    }
}

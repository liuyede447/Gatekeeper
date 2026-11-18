//! Small Win32 helpers: single instance, focusing, title bar colours, window icon, system theme.
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, IsIconic, LoadImageW, SendMessageW, SetForegroundWindow, ShowWindow,
    ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE, SW_RESTORE, WM_SETICON,
};

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

pub struct SingleInstance(HANDLE);
impl SingleInstance {
    pub fn acquire(name: &str) -> Option<Self> {
        let n = wide(name);
        let h = unsafe { CreateMutexW(std::ptr::null(), 1, n.as_ptr()) };
        if h.is_null() { return Some(SingleInstance(h)); }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { CloseHandle(h) };
            return None;
        }
        Some(SingleInstance(h))
    }
}
impl Drop for SingleInstance {
    fn drop(&mut self) { if !self.0.is_null() { unsafe { CloseHandle(self.0) }; } }
}

pub fn focus_existing(title: &str) {
    let t = wide(title);
    let h = unsafe { FindWindowW(std::ptr::null(), t.as_ptr()) };
    if h.is_null() { return; }
    unsafe {
        if IsIconic(h) != 0 { ShowWindow(h, SW_RESTORE); }
        SetForegroundWindow(h);
    }
}

/// Our own top-level window, found by title and owning process.
pub fn own_window(title: &str) -> Option<HWND> {
    let t = wide(title);
    let h = unsafe { FindWindowW(std::ptr::null(), t.as_ptr()) };
    if h.is_null() { return None; }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    (pid == unsafe { GetCurrentProcessId() }).then_some(h)
}

/// Dark/light title bar and caption colour matching the app background (Windows 11).
pub fn style_title_bar(hwnd: HWND, dark: bool, caption_rgb: [u8; 3], text_rgb: [u8; 3]) {
    let colorref = |c: [u8; 3]| (c[0] as u32) | ((c[1] as u32) << 8) | ((c[2] as u32) << 16);
    unsafe {
        let v: i32 = dark as i32;
        DwmSetWindowAttribute(hwnd, 20, &v as *const _ as _, 4); // DWMWA_USE_IMMERSIVE_DARK_MODE
        let cap = colorref(caption_rgb);
        DwmSetWindowAttribute(hwnd, 35, &cap as *const _ as _, 4); // DWMWA_CAPTION_COLOR
        let border = cap;
        DwmSetWindowAttribute(hwnd, 34, &border as *const _ as _, 4); // DWMWA_BORDER_COLOR
        let txt = colorref(text_rgb);
        DwmSetWindowAttribute(hwnd, 36, &txt as *const _ as _, 4); // DWMWA_TEXT_COLOR
    }
}

/// Use the icon embedded in the exe (resource id 1) for the title bar and Alt+Tab.
pub fn set_window_icon(hwnd: HWND) {
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        for (kind, size) in [(ICON_SMALL, 16), (ICON_BIG, 32)] {
            let icon = LoadImageW(module, 1 as _, IMAGE_ICON, size, size, if size == 0 { LR_DEFAULTSIZE } else { 0 });
            if !icon.is_null() { SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize); }
        }
    }
}

/// Windows "app mode": true when apps should use the dark theme.
pub fn system_prefers_dark() -> bool {
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("AppsUseLightTheme");
    let mut data: u32 = 1;
    let mut size: u32 = 4;
    let rc = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut data as *mut _ as _, &mut size)
    };
    rc == 0 && data == 0
}

pub fn attach_console() {
    #[link(name = "kernel32")]
    extern "system" { fn AttachConsole(pid: u32) -> i32; }
    unsafe { AttachConsole(u32::MAX) };
}

/// A job object that kills every assigned process when the last handle closes (our exit included),
/// so the line core never outlives its supervisor.
pub struct KillOnCloseJob(HANDLE);
impl KillOnCloseJob {
    pub fn new() -> Option<Self> {
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() { return None; }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(h, JobObjectExtendedLimitInformation, &info as *const _ as _, std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
            if ok == 0 { CloseHandle(h); return None; }
            Some(KillOnCloseJob(h))
        }
    }
    pub fn assign(&self, child: &std::process::Child) {
        use std::os::windows::io::AsRawHandle;
        unsafe { windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE) };
    }
}
impl Drop for KillOnCloseJob {
    fn drop(&mut self) { unsafe { CloseHandle(self.0) }; }
}

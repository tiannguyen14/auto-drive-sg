//! Giữ máy không ngủ khi đang tải. Thả guard ra là máy ngủ lại bình thường.

#[cfg(target_os = "macos")]
pub struct KeepAwake(std::process::Child);

#[cfg(target_os = "macos")]
impl KeepAwake {
    /// Dùng `caffeinate` có sẵn của macOS; `-w` để nó tự thoát nếu app bị tắt ngang.
    pub fn new() -> Option<Self> {
        std::process::Command::new("/usr/bin/caffeinate")
            .args(["-i", "-w", &std::process::id().to_string()])
            .spawn()
            .ok()
            .map(KeepAwake)
    }
}

#[cfg(target_os = "macos")]
impl Drop for KeepAwake {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(windows)]
pub struct KeepAwake(Option<std::sync::mpsc::Sender<()>>);

#[cfg(windows)]
impl KeepAwake {
    /// SetThreadExecutionState chỉ có hiệu lực khi luồng gọi còn sống, nên giữ một luồng riêng.
    pub fn new() -> Option<Self> {
        use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
            let _ = rx.recv();
            SetThreadExecutionState(ES_CONTINUOUS);
        });
        Some(KeepAwake(Some(tx)))
    }
}

#[cfg(windows)]
impl Drop for KeepAwake {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
pub struct KeepAwake;

#[cfg(not(any(target_os = "macos", windows)))]
impl KeepAwake {
    pub fn new() -> Option<Self> {
        None
    }
}

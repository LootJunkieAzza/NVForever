//! [design] A Windows progress window while the startup worker reads game data.
//! The Bevy window and its usual menu or loading screen take over after preparation.
//! A save handoff already has a visible cover in the previous process.

use nvf_play::load_task::LoadTask;
use std::ptr::null_mut;
use std::time::Duration;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn prepare<T: Send + 'static>(
    show: bool,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<Option<T>, String> {
    let mut task = LoadTask::spawn("nvf-startup", work)?;
    let window = show.then(StartupWindow::new);
    loop {
        if window.as_ref().is_some_and(|window| !window.dispatch()) {
            return Ok(None);
        }
        if let Some(result) = task.poll()? {
            return Ok(Some(result));
        }
        // A countdown is unnecessary; the window only needs regular message dispatch
        // while the worker is busy. A bounded wait also works without a visible window.
        std::thread::sleep(Duration::from_millis(16));
    }
}

struct StartupWindow(HWND);

impl StartupWindow {
    fn new() -> Self {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let text: Vec<u16> = "Loading NVForever…\0".encode_utf16().collect();
        // SAFETY: both strings are terminated, the class is a Win32 system class, and
        // creation, message dispatch and destruction stay on this thread.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                text.as_ptr(),
                WS_VISIBLE | WS_CAPTION | WS_SYSMENU,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                360,
                140,
                null_mut(),
                null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        Self(window)
    }

    fn dispatch(&self) -> bool {
        if self.0.is_null() {
            return true;
        }
        // SAFETY: all Win32 calls are on the creating thread. PeekMessageW initializes
        // the message when it succeeds. Bound the batch so input cannot starve polling.
        unsafe {
            let mut message = MSG::default();
            for _ in 0..64 {
                if PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                if message.message == WM_QUIT || (message.hwnd == self.0 && message.message == WM_CLOSE) {
                    return false;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            IsWindow(self.0) != 0
        }
    }
}

impl Drop for StartupWindow {
    fn drop(&mut self) {
        // SAFETY: this thread created the window and owns its lifetime.
        unsafe {
            if IsWindow(self.0) != 0 {
                DestroyWindow(self.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_esm::{edit, LoadOrder, Schema};

    #[test]
    fn startup_worker_preserves_plugin_order_and_reports_skipped_files() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("nvf-startup-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let schema = Schema::default();
        let empty = LoadOrder::new(&[]).unwrap();
        for name in ["Base.esm", "Addon.esp"] {
            let authored = edit::NewPlugin { name: name.into(), ..Default::default() };
            let bytes = edit::write_plugin(&empty, &schema, &authored, &[], &[]).unwrap().bytes;
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        let read = move |root: &std::path::Path| {
            let names = ["Base.esm".into(), "Absent.esp".into(), "Addon.esp".into()];
            let opened = crate::world::open_plugins(&names, |name| root.join(name));
            let order = LoadOrder::new(&opened.plugins).unwrap();
            let index = fnv_world::WorldIndex::build(&order, &schema);
            let names: Vec<_> = order.plugins.iter().map(|plugin| plugin.name.clone()).collect();
            (names, opened.dropped, index.cells.len())
        };
        let expected = read(&dir);
        let root = dir.clone();
        let actual = prepare(false, move || read(&root)).unwrap().unwrap();
        std::fs::remove_dir_all(dir).unwrap();

        assert_eq!(expected.0, ["Base.esm", "Addon.esp"]);
        assert_eq!(expected.1.len(), 1);
        assert!(expected.1[0].contains("Absent.esp"));
        assert_eq!(actual, expected);
    }
}

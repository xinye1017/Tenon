//! 界面不可用时用系统对话框报告错误；发布版本没有控制台，否则只会静默退出。

use std::{panic, thread};

/// 主线程崩溃会结束程序，因此只报告主线程。
pub fn report_panics() {
    let main = thread::current().id();
    let default = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        default(info);
        if thread::current().id() == main {
            show(&format!("Tenon 遇到错误，需要关闭。\n\n{info}"));
        }
    }));
}

#[cfg(windows)]
pub fn show(message: &str) {
    use windows_sys::{
        Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
        core::w,
    };

    let message: Vec<u16> = message.encode_utf16().chain([0]).collect();
    // SAFETY: 两个字符串都以 NUL 结尾，且在调用期间有效；允许没有父窗口。
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            w!("Tenon"),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
pub fn show(message: &str) {
    eprintln!("{message}");
}

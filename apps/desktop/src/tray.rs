//! 托盘图标、全局快捷键与登录时启动。
//!
//! 用一个不显示的顶层窗口接收系统消息；仅限消息的窗口收不到主题变化与任务栏重建的广播。

use std::{cell::Cell, mem::size_of};

use anyhow::Context as _;
use async_channel::{Receiver, Sender, unbounded};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::{
            LibraryLoader::GetModuleHandleW,
            Registry::{
                HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW,
                RegGetValueW, RegSetKeyValueW,
            },
        },
        UI::{
            HiDpi::GetDpiForSystem,
            HiDpi::GetSystemMetricsForDpi,
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_SPACE,
            },
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const CLASS: PCWSTR = w!("TenonTray");
const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_NAME: PCWSTR = w!("Tenon");
const ICON_MESSAGE: u32 = WM_APP + 1;
/// 另一个 Tenon 启动时，请已经在托盘中的这一个显示窗口。
const SHOW_MESSAGE: u32 = WM_APP + 2;
const HOTKEY: i32 = 1;

pub const HOTKEY_LABEL: &str = "Ctrl+Alt+空格";
/// 登录时启动使用的参数。
pub const BACKGROUND: &str = "--background";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Show,
    Shelf,
    Quit,
}

struct State {
    sender: Sender<Event>,
    /// 任务栏重建后需要重新添加图标。
    recreated: u32,
    icon: Cell<Option<HICON>>,
}

/// 销毁时移除图标并注销快捷键。
pub struct Tray {
    window: HWND,
    hotkey: bool,
}

impl Tray {
    pub fn new() -> anyhow::Result<(Self, Receiver<Event>)> {
        let (sender, receiver) = unbounded();
        // SAFETY: 在界面线程上调用；窗口过程与类名在程序运行期间有效，`State` 由窗口持有，
        // 在 `WM_NCDESTROY` 时释放。
        let window = unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(handle_message),
                hInstance: instance.into(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            // 再次注册会失败，此时类已经存在。
            RegisterClassW(&class);
            let state = Box::new(State {
                sender,
                recreated: RegisterWindowMessageW(w!("TaskbarCreated")),
                icon: Cell::new(None),
            });
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS,
                w!("Tenon 托盘"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            SetWindowLongPtrW(window, GWLP_USERDATA, Box::into_raw(state) as isize);
            window
        };
        let hotkey = false;
        Ok((Self { window, hotkey }, receiver))
    }

    pub fn show_icon(&self, shown: bool) -> anyhow::Result<()> {
        let state = state(self.window).context("托盘窗口已关闭")?;
        if shown {
            add_icon(self.window, state, NIM_ADD)
        } else {
            remove_icon(self.window, state);
            Ok(())
        }
    }

    pub fn set_hotkey(&mut self, enabled: bool) -> anyhow::Result<()> {
        self.set_key(enabled, VK_SPACE.0.into())
    }

    fn set_key(&mut self, enabled: bool, key: u32) -> anyhow::Result<()> {
        if enabled == self.hotkey {
            return Ok(());
        }
        // SAFETY: `window` 属于当前线程。
        unsafe {
            if enabled {
                let modifiers = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
                RegisterHotKey(Some(self.window), HOTKEY, modifiers, key)
                    .with_context(|| format!("无法使用 {HOTKEY_LABEL}，可能被其他程序占用"))?;
            } else {
                UnregisterHotKey(Some(self.window), HOTKEY)?;
            }
        }
        self.hotkey = enabled;
        Ok(())
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let _ = self.set_hotkey(false);
        if let Some(state) = state(self.window) {
            remove_icon(self.window, state);
        }
        // SAFETY: 窗口由本结构在同一线程创建。
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

fn state<'a>(window: HWND) -> Option<&'a State> {
    // SAFETY: 指针由 `Tray::new` 写入，在窗口销毁前有效；只在界面线程访问，且只取共享引用。
    unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const State).as_ref() }
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        ..Default::default()
    }
}

fn add_icon(
    window: HWND,
    state: &State,
    action: windows::Win32::UI::Shell::NOTIFY_ICON_MESSAGE,
) -> anyhow::Result<()> {
    let icon = load_icon(taskbar_is_light())?;
    let mut data = icon_data(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = ICON_MESSAGE;
    data.hIcon = icon;
    for (slot, unit) in data.szTip.iter_mut().zip("Tenon".encode_utf16()) {
        *slot = unit;
    }
    // SAFETY: `data` 已按要求初始化；系统复制图标，旧图标随后可以销毁。
    let added = unsafe { Shell_NotifyIconW(action, &data) }.as_bool();
    let unused = if added {
        state.icon.replace(Some(icon))
    } else {
        Some(icon)
    };
    if let Some(unused) = unused {
        // SAFETY: 图标由 `load_icon` 创建，已不再使用。
        let _ = unsafe { DestroyIcon(unused) };
    }
    anyhow::ensure!(added, "无法添加托盘图标");
    Ok(())
}

fn remove_icon(window: HWND, state: &State) {
    if let Some(icon) = state.icon.take() {
        // SAFETY: 图标由 `add_icon` 添加，移除之后才销毁。
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data(window));
            let _ = DestroyIcon(icon);
        }
    }
}

/// 浅色任务栏用深色图形，深色任务栏用浅色图形；与 Tenon 自己的主题无关。
fn load_icon(light: bool) -> anyhow::Result<HICON> {
    let bytes: &[u8] = if light {
        include_bytes!("../../../assets/brand/tenon-tray-light.ico")
    } else {
        include_bytes!("../../../assets/brand/tenon-tray-dark.ico")
    };
    // SAFETY: 只读取系统信息。
    let wanted = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
    let image = icon_image(bytes, wanted).context("托盘图标无效")?;
    // SAFETY: `image` 是图标文件中一个完整的图像。
    Ok(unsafe {
        CreateIconFromResourceEx(image, true, 0x0003_0000, wanted, wanted, LR_DEFAULTCOLOR)
    }?)
}

/// 不小于所需尺寸的最小图像，没有时取最大的。
fn icon_image(bytes: &[u8], wanted: i32) -> Option<&[u8]> {
    let count = u16::from_le_bytes(bytes.get(4..6)?.try_into().ok()?);
    let entries = bytes.get(6..)?.as_chunks::<16>().0;
    let entries = entries.iter().take(count.into());
    let size = |entry: &[u8; 16]| {
        if entry[0] == 0 {
            256
        } else {
            i32::from(entry[0])
        }
    };
    let entry = entries.min_by_key(|entry| {
        let size = size(entry);
        (size < wanted, (size - wanted).abs())
    })?;
    let number =
        |at: usize| u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]);
    let start = number(12) as usize;
    bytes.get(start..start + number(8) as usize)
}

fn taskbar_is_light() -> bool {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: 缓冲区与 `size` 相符，类型限定为 DWORD。没有这个值时任务栏为深色。
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    result.is_ok() && value != 0
}

unsafe extern "system" fn handle_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(state) = state(window) {
        // 只发送事件：系统可能在 GPUI 更新期间调用这里。
        let send = |event| {
            let _ = state.sender.try_send(event);
        };
        match message {
            WM_HOTKEY => send(Event::Shelf),
            SHOW_MESSAGE => send(Event::Show),
            ICON_MESSAGE => match lparam.0 as u32 {
                WM_LBUTTONUP => send(Event::Show),
                WM_RBUTTONUP => {
                    if let Some(event) = show_menu(window) {
                        send(event);
                    }
                }
                _ => {}
            },
            WM_SETTINGCHANGE | WM_DPICHANGED if state.icon.get().is_some() => {
                let _ = add_icon(window, state, NIM_MODIFY);
            }
            _ if message == state.recreated && state.icon.get().is_some() => {
                let _ = add_icon(window, state, NIM_ADD);
            }
            WM_NCDESTROY => {
                // SAFETY: 窗口不会再收到消息；指针来自 `Box::into_raw`，只释放一次。
                unsafe {
                    let state = SetWindowLongPtrW(window, GWLP_USERDATA, 0) as *mut State;
                    drop(Box::from_raw(state));
                }
            }
            _ => {}
        }
    }
    // SAFETY: 参数原样转交。
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn show_menu(window: HWND) -> Option<Event> {
    let items = [
        (Event::Show, w!("打开 Tenon")),
        (Event::Shelf, w!("收藏小窗")),
        (Event::Quit, w!("退出")),
    ];
    // SAFETY: 菜单在返回前销毁；先激活窗口，点击别处时菜单才会关闭。
    let chosen = unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (index, (event, label)) in items.iter().enumerate() {
            if *event == Event::Quit {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            let _ = AppendMenuW(menu, MF_STRING, index + 1, *label);
        }
        let mut position = POINT::default();
        let _ = GetCursorPos(&mut position);
        let _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, position.x, position.y, None, window, None);
        let _ = DestroyMenu(menu);
        chosen.0
    };
    let index = usize::try_from(chosen).ok()?.checked_sub(1)?;
    items.get(index).map(|(event, _)| *event)
}

/// 另一个使用托盘或快捷键的 Tenon。
fn running() -> Option<HWND> {
    // SAFETY: 类名为静态字符串。
    unsafe { FindWindowW(CLASS, None) }.ok()
}

pub fn is_running() -> bool {
    running().is_some()
}

/// 已有使用托盘或快捷键的 Tenon 时返回 `true`，并按需请它显示窗口。
pub fn show_running(show: bool) -> bool {
    let Some(window) = running() else {
        return false;
    };
    if show {
        // SAFETY: 只向找到的窗口投递消息；窗口可能随时关闭，此时投递失败。
        unsafe {
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            let _ = AllowSetForegroundWindow(process);
            return PostMessageW(Some(window), SHOW_MESSAGE, WPARAM(0), LPARAM(0)).is_ok();
        }
    }
    true
}

/// 显示或隐藏整个窗口。异步执行：同步调用会在 GPUI 更新期间重入它的窗口过程。
pub fn set_shown(window: &gpui_kit::Window, shown: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let handle = HasWindowHandle::window_handle(window);
    if let Ok(RawWindowHandle::Win32(handle)) = handle.map(|handle| handle.as_raw()) {
        let window = HWND(handle.hwnd.get() as _);
        // SAFETY: 只投递显示状态。
        let _ = unsafe {
            let command = match shown {
                false => SW_HIDE,
                true if IsIconic(window).as_bool() => SW_RESTORE,
                true => SW_SHOW,
            };
            ShowWindowAsync(window, command)
        };
    }
}

pub fn launches_at_login() -> bool {
    // SAFETY: 不请求数据，只检查值是否存在。
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    }
    .is_ok()
}

/// 只写当前用户的登录启动项。
pub fn set_launch_at_login(enabled: bool) -> anyhow::Result<()> {
    if !enabled {
        // SAFETY: 名称为静态字符串。
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME) };
        if result != ERROR_FILE_NOT_FOUND {
            result.ok().context("无法取消登录时启动")?;
        }
        return Ok(());
    }
    let program = std::env::current_exe()?;
    let command = HSTRING::from(format!("\"{}\" {BACKGROUND}", program.display()));
    let bytes = (command.len() + 1) * size_of::<u16>();
    // SAFETY: `command` 以零结尾，`bytes` 包含结尾的零。
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_NAME,
            REG_SZ.0,
            Some(command.as_ptr().cast()),
            bytes as u32,
        )
    };
    result.ok().context("无法设置登录时启动")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_closest_to_the_taskbar_size_is_used() {
        let bytes = include_bytes!("../../../assets/brand/tenon-tray-dark.ico");
        let width = |wanted| {
            let image = icon_image(bytes, wanted).unwrap();
            // PNG 在第 16 字节、BMP 在第 4 字节记录宽度。
            if image.starts_with(b"\x89PNG") {
                u32::from_be_bytes(image[16..20].try_into().unwrap())
            } else {
                u32::from_le_bytes(image[4..8].try_into().unwrap())
            }
        };
        let sizes = [16, 20, 24, 32, 40, 48, 64].map(width);
        assert_eq!(sizes, [16, 24, 24, 32, 48, 48, 48]);
        assert!(load_icon(true).is_ok() && load_icon(false).is_ok());
    }

    #[test]
    fn the_hotkey_and_window_are_released() {
        use windows::Win32::{
            Foundation::ERROR_HOTKEY_ALREADY_REGISTERED, UI::Input::KeyboardAndMouse::VK_F23,
        };
        // 实测默认快捷键。桌面上的其他程序可能已占用它，只允许系统明确报告这一种冲突。
        let (mut tray, _events) = Tray::new().unwrap();
        match tray.set_hotkey(true) {
            Ok(()) => {
                drop(tray);
                let (mut reopened, _) = Tray::new().unwrap();
                reopened.set_hotkey(true).unwrap();
            }
            Err(error) => {
                assert_eq!(
                    error.downcast_ref::<windows::core::Error>().unwrap().code(),
                    ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult()
                );
                assert!(!tray.hotkey);
            }
        }
        // 无论默认键是否冲突，真实注册、检测独占、释放后再次注册都必须通过。
        let (mut first, _) = Tray::new().unwrap();
        let (mut second, _) = Tray::new().unwrap();
        let key = VK_F23.0.into();
        first.set_key(true, key).unwrap();
        assert!(second.set_key(true, key).is_err());
        drop(first);
        second.set_key(true, key).unwrap();
    }
}

//! 接收从其他程序拖入与粘贴的内容。
//!
//! GPUI 0.3.0 在 Windows 上只接收文件拖放，这里用自己的拖放目标替换它，另外接收文字与网址。

use async_channel::{Receiver, Sender, unbounded};
use gpui_kit::{Pixels, Point, Window, point, px};
use tenon_core::capture::{MAX_TEXT_BYTES, Payload, clipboard_html};
use windows::{
    Win32::{
        Foundation::{HWND, POINT, POINTL, S_OK},
        Graphics::Gdi::ScreenToClient,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject,
                STGMEDIUM, TYMED_HGLOBAL,
            },
            DataExchange::RegisterClipboardFormatW,
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{
                CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
                IDropTarget, IDropTarget_Impl, OleGetClipboard, RegisterDragDrop, ReleaseStgMedium,
                RevokeDragDrop,
            },
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::Shell::{CLSID_DragDropHelper, DragQueryFileW, HDROP, IDropTargetHelper},
    },
    core::{PCWSTR, Ref, Result, implement, w},
};

/// 拖动过程中的事件，坐标为窗口内的逻辑像素。
#[derive(Debug)]
pub enum Drag {
    /// 拖入窗口；只含文件路径，文字在松手后读取。
    Entered(Hint, Point<Pixels>),
    Moved(Point<Pixels>),
    Left,
    Dropped(Option<Payload>, Point<Pixels>),
}

/// 松手之前能够知道的内容，用于说明松手后会发生什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hint {
    Files(Vec<std::path::PathBuf>),
    Url,
    Text,
}

/// 替换 GPUI 的拖放目标。窗口关闭时由 GPUI 注销。
pub fn accept_drops(window: &Window) -> anyhow::Result<Receiver<Drag>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let handle = HasWindowHandle::window_handle(window)
        .map_err(|error| anyhow::anyhow!("无法取得窗口：{error}"))?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        anyhow::bail!("不支持的窗口类型");
    };
    let hwnd = HWND(handle.hwnd.get() as _);
    let (sender, receiver) = unbounded();
    // SAFETY: 在创建窗口的线程上调用；`hwnd` 属于仍然存在的窗口。
    unsafe {
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let target: IDropTarget = DropTarget {
            hwnd,
            sender,
            helper,
        }
        .into();
        let _ = RevokeDragDrop(hwnd);
        RegisterDragDrop(hwnd, &target)?;
    }
    Ok(receiver)
}

/// 读取剪贴板中的文件、网址或文字。
pub fn clipboard() -> Option<Payload> {
    // SAFETY: GPUI 已在主线程初始化 OLE。
    let data = unsafe { OleGetClipboard() }.ok()?;
    read(&data)
}

#[implement(IDropTarget)]
struct DropTarget {
    hwnd: HWND,
    sender: Sender<Drag>,
    /// 显示来源程序提供的拖动图像。
    helper: Option<IDropTargetHelper>,
}

impl DropTarget {
    fn position(&self, position: &POINTL) -> Point<Pixels> {
        let mut client = POINT {
            x: position.x,
            y: position.y,
        };
        // SAFETY: `hwnd` 在注销拖放目标之前一直有效。
        let scale = unsafe {
            let _ = ScreenToClient(self.hwnd, &mut client);
            windows_sys::Win32::UI::HiDpi::GetDpiForWindow(self.hwnd.0) as f32 / 96.
        };
        let scale = if scale > 0. { scale } else { 1. };
        point(px(client.x as f32 / scale), px(client.y as f32 / scale))
    }

    /// 不能在系统回调中直接更新界面，交给主线程稍后处理。
    fn send(&self, drag: Drag) {
        let _ = self.sender.try_send(drag);
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        position: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = data.ok()?;
        let hint = hint(data);
        // SAFETY: 系统保证 `effect` 与 `data` 在调用期间有效。
        unsafe {
            *effect = match hint {
                Some(_) => DROPEFFECT_COPY,
                None => DROPEFFECT_NONE,
            };
            if let Some(helper) = &self.helper {
                let _ = helper.DragEnter(self.hwnd, data, &screen(position), *effect);
            }
        }
        if let Some(hint) = hint {
            self.send(Drag::Entered(hint, self.position(position)));
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        position: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        // SAFETY: 同上。没有可识别的内容时来源程序不会收到松手事件。
        unsafe {
            *effect &= DROPEFFECT_COPY;
            if let Some(helper) = &self.helper {
                let _ = helper.DragOver(&screen(position), *effect);
            }
        }
        self.send(Drag::Moved(self.position(position)));
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(helper) = &self.helper {
            // SAFETY: 与 `DragEnter` 成对调用。
            let _ = unsafe { helper.DragLeave() };
        }
        self.send(Drag::Left);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        position: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = data.ok()?;
        // SAFETY: 同 `DragEnter`。只报告复制，来源程序不会删除原件。
        unsafe {
            *effect = DROPEFFECT_COPY;
            if let Some(helper) = &self.helper {
                let _ = helper.Drop(data, &screen(position), *effect);
            }
        }
        self.send(Drag::Dropped(read(data), self.position(position)));
        Ok(())
    }
}

fn screen(position: &POINTL) -> POINT {
    POINT {
        x: position.x,
        y: position.y,
    }
}

/// 浏览器拖出链接时提供网址，拖出选中的文字时没有。
const URL: PCWSTR = w!("UniformResourceLocatorW");
const HTML: PCWSTR = w!("HTML Format");

fn hint(data: &IDataObject) -> Option<Hint> {
    if has(data, CF_HDROP.0) {
        return Some(Hint::Files(files(data)?));
    }
    if has(data, registered(URL)) {
        return Some(Hint::Url);
    }
    (has(data, CF_UNICODETEXT.0) || has(data, registered(HTML))).then_some(Hint::Text)
}

fn read(data: &IDataObject) -> Option<Payload> {
    if has(data, CF_HDROP.0) {
        return files(data).map(Payload::Files);
    }
    if let Some(url) = text(data, registered(URL)) {
        let payload = Payload::text(url, None);
        if matches!(payload, Payload::Url(_)) {
            return Some(payload);
        }
    }
    let origin = bytes(data, registered(HTML))
        .and_then(|html| clipboard_html(&html))
        .and_then(|(_, origin)| origin);
    Some(Payload::text(text(data, CF_UNICODETEXT.0)?, origin))
}

fn registered(name: PCWSTR) -> u16 {
    // SAFETY: `name` 是以零结尾的静态字符串。注册的格式编号总在 u16 范围内。
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

fn format(id: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: id,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn has(data: &IDataObject, id: u16) -> bool {
    // SAFETY: `format` 在调用期间有效。
    unsafe { data.QueryGetData(&format(id)) == S_OK }
}

/// 取出一种格式，用完后释放。
fn with_medium<T>(
    data: &IDataObject,
    id: u16,
    read: impl FnOnce(&STGMEDIUM) -> Option<T>,
) -> Option<T> {
    // SAFETY: 请求的是 HGLOBAL，因此联合体中的 `hGlobal` 有效；读取之后才释放。
    unsafe {
        let mut medium = data.GetData(&format(id)).ok()?;
        let result = if medium.tymed == TYMED_HGLOBAL.0 as u32 && !medium.u.hGlobal.is_invalid() {
            read(&medium)
        } else {
            None
        };
        ReleaseStgMedium(&mut medium);
        result
    }
}

fn files(data: &IDataObject) -> Option<Vec<std::path::PathBuf>> {
    use std::os::windows::ffi::OsStringExt as _;

    with_medium(data, CF_HDROP.0, |medium| {
        // SAFETY: CF_HDROP 的内容就是 HDROP；缓冲区比名称多留一个结尾的零。
        unsafe {
            let drop = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(drop, u32::MAX, None);
            let paths: Vec<_> = (0..count)
                .map(|index| {
                    let length = DragQueryFileW(drop, index, None) as usize;
                    let mut name = vec![0; length + 1];
                    DragQueryFileW(drop, index, Some(&mut name));
                    std::ffi::OsString::from_wide(&name[..length]).into()
                })
                .collect();
            (!paths.is_empty()).then_some(paths)
        }
    })
}

fn bytes(data: &IDataObject, id: u16) -> Option<Vec<u8>> {
    with_medium(data, id, |medium| {
        // SAFETY: 锁定期间指针指向 `GlobalSize` 字节。
        unsafe {
            let memory = medium.u.hGlobal;
            let size = GlobalSize(memory);
            let start = GlobalLock(memory).cast::<u8>();
            if start.is_null() {
                return None;
            }
            // 多读一点，由调用方判断是否超限。
            let size = size.min(2 * MAX_TEXT_BYTES + 4);
            let content = std::slice::from_raw_parts(start, size).to_vec();
            let _ = GlobalUnlock(memory);
            Some(content)
        }
    })
}

fn text(data: &IDataObject, id: u16) -> Option<String> {
    let bytes = bytes(data, id)?;
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .take_while(|unit| *unit != 0);
    let text: String = char::decode_utf16(units)
        .map(|character| character.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    Some(text.replace("\r\n", "\n"))
}

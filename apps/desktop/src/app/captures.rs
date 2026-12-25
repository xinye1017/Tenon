//! 收藏拖入与粘贴的内容。保存边界见 `docs/adr/0006-inbox-writes.md`。

use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use gpui_kit::{
    assets::IconName as LucideName,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::{
    capture::{self, FolderFiles, Intake, Item, Payload, Source},
    inbox::{self, Staged},
    links::is_image,
    workspace::{is_markdown, is_text},
};

use super::Tenon;

actions!(tenon, [CaptureClipboard]);

/// 窗口底部这一部分用于只读打开，其余位置都是保存。
const OPEN_ZONE: f32 = 0.3;

#[derive(Default)]
pub(super) struct Captures {
    drag: Option<Drag>,
    /// 上次绘制时的窗口大小。
    pub viewport: Size<Pixels>,
    /// 用户还没有选定收件箱时等待保存的内容。
    waiting: Option<Payload>,
    folders: Option<Folders>,
    report: Option<Report>,
}

struct Drag {
    position: Point<Pixels>,
    text: SharedString,
    path: Option<PathBuf>,
    alternative: Alternative,
    _inspect: Task<()>,
}

/// 除保存之外还可以做的事。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Alternative {
    None,
    OpenFile,
    OpenFolder,
}

/// 等待用户决定的文件夹。
struct Folders {
    scans: Vec<(PathBuf, std::result::Result<FolderFiles, SharedString>)>,
}

struct Report {
    saved: Vec<PathBuf>,
    failed: Vec<SharedString>,
    finished: bool,
}

/// 收件箱中的一个新文件；`folder` 相对收件箱。
pub(super) struct Placed {
    folder: Option<PathBuf>,
    item: Item,
}

impl Tenon {
    pub(super) fn accept_drops(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        if !cfg!(test) {
            let drags = match crate::exchange::accept_drops(window) {
                Ok(drags) => drags,
                Err(error) => {
                    return self.show_notice(format!("无法接收拖入的内容：{error}"), cx);
                }
            };
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(drag) = drags.recv().await {
                    let handled = this.update_in(cx, |this, window, cx| {
                        this.handle_drag(drag, window, cx);
                    });
                    if handled.is_err() {
                        return;
                    }
                }
            })
            .detach();
        }
        #[cfg(not(windows))]
        let _ = (window, cx);
    }

    #[cfg(windows)]
    fn handle_drag(
        &mut self,
        drag: crate::exchange::Drag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::exchange::{Drag as Event, Hint};

        match drag {
            Event::Entered(hint, position) => {
                let (text, path): (SharedString, _) = match hint {
                    Hint::Url => ("网址".into(), None),
                    Hint::Text => ("文字".into(), None),
                    Hint::Files(mut paths) if paths.len() == 1 => {
                        let path = paths.remove(0);
                        (format!("“{}”", name(&path)).into(), Some(path))
                    }
                    Hint::Files(paths) => (format!("{} 项", paths.len()).into(), None),
                };
                self.begin_drag(text, path, position, cx);
            }
            Event::Moved(position) => {
                if let Some(drag) = &mut self.captures.drag {
                    drag.position = position;
                    cx.notify();
                }
            }
            Event::Left => {
                self.captures.drag = None;
                cx.notify();
            }
            Event::Dropped(payload, position) => {
                window.activate_window();
                match payload {
                    Some(payload) => self.drop_payload(payload, position, window, cx),
                    None => {
                        self.captures.drag = None;
                        self.show_notice("无法读取拖入的内容，没有保存".into(), cx);
                    }
                }
            }
        }
    }

    pub(super) fn begin_drag(
        &mut self,
        text: SharedString,
        path: Option<PathBuf>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        // 网络磁盘可能很慢，不在界面线程查询文件类型。
        let inspect = path.clone().map_or(Task::ready(()), |path| {
            cx.spawn(async move |this, cx| {
                let alternative = cx.background_spawn(async move { alternative(&path) }).await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(drag) = &mut this.captures.drag {
                        drag.alternative = alternative;
                        cx.notify();
                    }
                });
            })
        });
        self.captures.drag = Some(Drag {
            position,
            text,
            path,
            alternative: Alternative::None,
            _inspect: inspect,
        });
        cx.notify();
    }

    /// 松手位置决定保存还是打开；没有可打开的内容时总是保存。
    pub(super) fn drop_payload(
        &mut self,
        payload: Payload,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let drag = self.captures.drag.take();
        let opened = drag
            .filter(|drag| drag.alternative != Alternative::None)
            .filter(|_| in_open_zone(position, window.viewport_size()))
            .and_then(|drag| Some((drag.path?, drag.alternative)));
        match opened {
            Some((path, Alternative::OpenFolder)) => self.open_workspace(&path, window, cx),
            Some((path, _)) => self.open_read_only(&path, window, cx),
            None => self.capture(payload, cx),
        }
        cx.notify();
    }

    /// 在所在文件夹中打开一个文件，不保存副本。
    fn open_read_only(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let inside = |this: &Self| {
            this.session
                .as_ref()
                .is_some_and(|session| session.workspace.contains(path))
        };
        if !inside(self)
            && let Some(folder) = path.parent()
        {
            self.open_workspace(folder, window, cx);
        }
        if inside(self) {
            self.navigate(path.to_owned(), None, cx);
        }
    }

    pub(super) fn capture_clipboard(
        &mut self,
        _: &CaptureClipboard,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(windows)]
        let payload = if cfg!(test) {
            None
        } else {
            crate::exchange::clipboard()
        };
        #[cfg(not(windows))]
        let payload = None;
        match payload.or_else(|| clipboard_payload(cx.read_from_clipboard()?)) {
            Some(payload) => self.capture(payload, cx),
            None => self.show_notice("剪贴板中没有可以收藏的内容".into(), cx),
        }
    }

    pub(super) fn capture(&mut self, payload: Payload, cx: &mut Context<Self>) {
        let Some(inbox) = self.settings.inbox.clone() else {
            self.captures.waiting = Some(payload);
            return cx.notify();
        };
        let excluded = self.settings.excluded_names.clone();
        cx.spawn(async move |this, cx| {
            let target = inbox.clone();
            let result = cx
                .background_spawn(async move {
                    let intake = capture::inspect(payload, &target)?;
                    let scans = intake.folders.iter().map(|folder| {
                        let scan = capture::scan_folder(folder, &target, excluded.clone());
                        (
                            folder.clone(),
                            scan.map_err(|error| error.to_string().into()),
                        )
                    });
                    Ok::<_, tenon_core::Error>((scans.collect::<Vec<_>>(), intake))
                })
                .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok((scans, intake)) => this.receive(inbox, scans, intake, cx),
                Err(error) => this.show_notice(error.to_string(), cx),
            });
        })
        .detach();
    }

    fn receive(
        &mut self,
        inbox: PathBuf,
        scans: Vec<(PathBuf, std::result::Result<FolderFiles, SharedString>)>,
        intake: Intake,
        cx: &mut Context<Self>,
    ) {
        if !scans.is_empty() {
            self.captures.folders = Some(Folders { scans });
        }
        let placed = intake.items.into_iter();
        let placed: Vec<_> = placed.map(|item| Placed { folder: None, item }).collect();
        if !placed.is_empty() || !intake.skipped.is_empty() {
            self.save(inbox, placed, intake.skipped, cx);
        }
        cx.notify();
    }

    /// 用户选定收件箱之后，继续保存刚才的内容。
    pub(super) fn resume_capture(&mut self, cx: &mut Context<Self>) {
        if let Some(payload) = self.captures.waiting.take() {
            self.capture(payload, cx);
        }
    }

    fn import_folders(&mut self, cx: &mut Context<Self>) {
        let (Some(folders), Some(inbox)) =
            (self.captures.folders.take(), self.settings.inbox.clone())
        else {
            return;
        };
        let target = inbox.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { place_folders(folders, &target) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let (placed, failed) = result;
                this.save(inbox, placed, failed, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn save(
        &mut self,
        inbox: PathBuf,
        placed: Vec<Placed>,
        failed: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.captures.report = Some(Report {
            saved: Vec::new(),
            failed: failed.into_iter().map(Into::into).collect(),
            finished: placed.is_empty(),
        });
        cx.spawn(async move |this, cx| {
            let count = placed.len();
            for (index, placed) in placed.into_iter().enumerate() {
                let inbox = inbox.clone();
                let result = cx
                    .background_spawn(async move { save_one(&inbox, &placed) })
                    .await;
                let updated = this.update(cx, |this, cx| {
                    if let Some(report) = &mut this.captures.report {
                        match result {
                            Ok(path) => report.saved.push(path),
                            Err(error) => report.failed.push(error.to_string().into()),
                        }
                        report.finished = index + 1 == count;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }
}

fn save_one(inbox: &Path, placed: &Placed) -> tenon_core::Result<PathBuf> {
    let directory = match &placed.folder {
        Some(folder) => inbox.join(folder),
        None => inbox.to_owned(),
    };
    let staged = Staged::write(&directory, &placed.item.source, &AtomicBool::new(false))?;
    staged.commit(&placed.item.name, |_, _| Ok(()))
}

/// 在收件箱中为每个文件夹新建同名文件夹，保留其中的层级。
fn place_folders(folders: Folders, inbox: &Path) -> (Vec<Placed>, Vec<String>) {
    let (mut placed, mut failed) = (Vec::new(), Vec::new());
    for (source, scan) in folders.scans {
        let files = match scan {
            Ok(files) => files,
            Err(error) => {
                failed.push(error.to_string());
                continue;
            }
        };
        let created = match inbox::create_folder(inbox, &files.name) {
            Ok(created) => created,
            Err(error) => {
                failed.push(error.to_string());
                continue;
            }
        };
        for file in files.files {
            let folder = created.join(file.parent().unwrap_or(Path::new("")));
            if let Err(error) = std::fs::create_dir_all(&folder) {
                failed.push(format!("{}：{error}", folder.display()));
                continue;
            }
            placed.push(Placed {
                folder: folder.strip_prefix(inbox).ok().map(Path::to_owned),
                item: Item {
                    name: name(&file),
                    source: Source::File(source.join(&file)),
                },
            });
        }
    }
    (placed, failed)
}

fn clipboard_payload(item: ClipboardItem) -> Option<Payload> {
    let mut text = None;
    for entry in item.into_entries() {
        match entry {
            ClipboardEntry::ExternalPaths(paths) => {
                return Some(Payload::Files(paths.paths().to_vec()));
            }
            ClipboardEntry::Image(image) => {
                let extension = match image.format() {
                    ImageFormat::Jpeg => "jpg",
                    ImageFormat::Webp => "webp",
                    ImageFormat::Gif => "gif",
                    ImageFormat::Svg => "svg",
                    ImageFormat::Bmp => "bmp",
                    ImageFormat::Tiff => "tiff",
                    ImageFormat::Ico => "ico",
                    _ => "png",
                };
                return Some(Payload::Image {
                    extension,
                    bytes: image.bytes().to_vec(),
                });
            }
            ClipboardEntry::String(string) => text = Some(string.text().to_owned()),
        }
    }
    Some(Payload::text(text?, None))
}

fn alternative(path: &Path) -> Alternative {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return Alternative::None;
    };
    if metadata.is_dir() {
        Alternative::OpenFolder
    } else if metadata.is_file() && (is_markdown(path) || is_text(path) || is_image(path)) {
        Alternative::OpenFile
    } else {
        Alternative::None
    }
}

fn in_open_zone(position: Point<Pixels>, window: Size<Pixels>) -> bool {
    position.y > window.height * (1. - OPEN_ZONE)
}

fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl Tenon {
    pub(super) fn render_drop_overlay(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let drag = self.captures.drag.as_ref()?;
        let theme = cx.theme();
        let zone = |text: String, detail: &'static str, active: bool| {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .p_4()
                .rounded(theme.radius)
                .border_2()
                .border_dashed()
                .border_color(if active { theme.primary } else { theme.border })
                .when(active, |this| this.bg(theme.primary.opacity(0.08)))
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(text),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(detail),
                )
        };
        let has_open = drag.alternative != Alternative::None;
        let opening = has_open && in_open_zone(drag.position, self.captures.viewport);
        let saved = match self.settings.inbox {
            None => "松手后先选择收件箱，选定之前不保存",
            Some(_) if drag.alternative == Alternative::OpenFolder => "松手后显示文件数量，再确认",
            Some(_) => "松手后复制到收件箱，原文件不变",
        };
        let save = match drag.alternative {
            Alternative::OpenFolder => format!("导入 {}", drag.text),
            _ => format!("收藏 {}", drag.text),
        };
        Some(
            v_flex()
                .debug_selector(|| "drop-overlay".into())
                .absolute()
                .inset_0()
                .p_4()
                .gap_4()
                .bg(theme.background.opacity(0.94))
                .child(div().flex_1().min_h_0().child(zone(save, saved, !opening)))
                .when(has_open, |this| {
                    let text = match drag.alternative {
                        Alternative::OpenFolder => "作为工作区打开",
                        _ => "只读打开",
                    };
                    this.child(
                        div()
                            .flex_none()
                            .h(self.captures.viewport.height * OPEN_ZONE - px(24.))
                            .child(zone(text.into(), "不保存副本", opening)),
                    )
                }),
        )
    }

    /// 等待用户决定的内容，以及保存的结果。
    pub(super) fn render_captures(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if self.captures.waiting.is_some() {
            rows.push(
                capture_row("capture-waiting", cx)
                    .child(text_cell("还没有保存。请先选择收件箱，选定后继续。".into()))
                    .child(
                        Button::new("capture-choose-inbox")
                            .primary()
                            .small()
                            .label("选择收件箱…")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_inbox(window, cx);
                            })),
                    )
                    .child(
                        Button::new("capture-discard")
                            .ghost()
                            .small()
                            .label("放弃")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.captures.waiting = None;
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        if let Some(folders) = &self.captures.folders {
            rows.push(self.render_folders(folders, cx).into_any_element());
        }
        if let Some(report) = &self.captures.report {
            rows.push(self.render_report(report, cx).into_any_element());
        }
        rows
    }

    fn render_folders(&self, folders: &Folders, cx: &mut Context<Self>) -> impl IntoElement {
        let details: Vec<_> = folders
            .scans
            .iter()
            .map(|(path, scan)| match scan {
                Ok(files) if files.links > 0 => format!(
                    "{}：{} 个文件，另有 {} 个链接不跟随",
                    name(path),
                    files.files.len(),
                    files.links
                ),
                Ok(files) => format!("{}：{} 个文件", name(path), files.files.len()),
                Err(error) => format!("{}：{error}", name(path)),
            })
            .collect();
        let importable = folders
            .scans
            .iter()
            .any(|(_, scan)| scan.as_ref().is_ok_and(|files| !files.files.is_empty()));
        let single = match folders.scans.as_slice() {
            [(path, _)] => Some(path.clone()),
            _ => None,
        };
        capture_row("capture-folders", cx)
            .child(text_cell(details.join("；").into()))
            .when_some(single, |this, path| {
                this.child(
                    Button::new("folder-open")
                        .debug_selector(|| "folder-open".into())
                        .outline()
                        .small()
                        .label("作为工作区打开")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.captures.folders = None;
                            this.open_workspace(&path, window, cx);
                        })),
                )
            })
            .when(importable, |this| {
                this.child(
                    Button::new("folder-import")
                        .debug_selector(|| "folder-import".into())
                        .primary()
                        .small()
                        .label("复制到收件箱")
                        .on_click(cx.listener(|this, _, _, cx| this.import_folders(cx))),
                )
            })
            .child(
                Button::new("folder-cancel")
                    .ghost()
                    .small()
                    .label("取消")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.captures.folders = None;
                        cx.notify();
                    })),
            )
    }
}

impl Tenon {
    fn render_report(&self, report: &Report, cx: &mut Context<Self>) -> impl IntoElement {
        let summary: SharedString = match report.saved.as_slice() {
            _ if !report.finished => "正在保存…".into(),
            [] => "没有保存任何文件".into(),
            [path] => format!("已保存到收件箱：{}", name(path)).into(),
            paths => format!("已保存到收件箱：{} 个文件", paths.len()).into(),
        };
        let failed = report
            .failed
            .iter()
            .take(5)
            .cloned()
            .map(|error| div().text_color(cx.theme().muted_foreground).child(error));
        let more = report.failed.len().saturating_sub(5);
        let saved = report.saved.first().cloned().filter(|_| report.finished);
        capture_row("capture-report", cx)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(summary)
                    .children(failed)
                    .when(more > 0, |this| {
                        this.child(format!("另有 {more} 项没有保存"))
                    }),
            )
            .when_some(saved, |this, path| {
                let shown = path.clone();
                this.child(
                    Button::new("capture-open")
                        .ghost()
                        .small()
                        .label("打开")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_read_only(&path, window, cx);
                        })),
                )
                .child(
                    Button::new("capture-reveal")
                        .ghost()
                        .small()
                        .label("在资源管理器中显示")
                        .on_click(move |_, _, cx| cx.reveal_path(&shown)),
                )
            })
            .child(
                Button::new("capture-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.captures.report = None;
                        cx.notify();
                    })),
            )
    }
}

fn capture_row(id: &'static str, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .debug_selector(move || id.into())
        .w_full()
        .flex_none()
        .px_4()
        .py_2()
        .gap_2()
        .text_sm()
        .bg(theme.primary.opacity(0.08))
        .border_b_1()
        .border_color(theme.border)
        .child(Icon::new(LucideName::Inbox).small().flex_none())
}

fn text_cell(text: SharedString) -> Div {
    div().flex_1().min_w_0().child(text)
}

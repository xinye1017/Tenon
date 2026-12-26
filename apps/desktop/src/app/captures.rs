//! 收藏拖入与粘贴的内容。保存边界见 `docs/adr/0006-inbox-writes.md`。

mod suggestions;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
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
    inbox,
    jobs::{Job, State, Store},
    links::is_image,
    workspace::{is_markdown, is_text},
};

use tenon_ui::surface::{self, Tone};

use super::{
    Tenon,
    home::{elapsed, now, section_with_count},
};

actions!(tenon, [CaptureClipboard]);

/// 窗口底部这一部分用于只读打开，其余位置都是保存。
const OPEN_ZONE: f32 = 0.3;
const MAX_RUNNING: usize = 2;
/// 主页最多显示的任务数。
const MAX_SHOWN: usize = 8;

#[derive(Default)]
pub(super) struct Captures {
    suggestions: suggestions::Suggestions,
    drag: Option<Drag>,
    /// 上次绘制时的窗口大小。
    pub viewport: Size<Pixels>,
    /// 用户还没有选定收件箱时等待保存的内容。
    waiting: Option<Payload>,
    folders: Option<Folders>,
    report: Option<Report>,
    /// 无法使用时不收藏，原因已经提示。
    store: Option<Arc<Store>>,
    /// 从新到旧。
    pub jobs: Vec<Job>,
    /// 正在运行的任务与取消标志。
    running: HashMap<String, Arc<AtomicBool>>,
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

/// 一次收藏的结果；各项的状态见 `Captures::jobs`。
struct Report {
    jobs: HashSet<String>,
    /// 没有登记为任务的内容与原因。
    skipped: Vec<SharedString>,
    accepted: bool,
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

    /// 等待用户选择收件箱，或选择如何处理文件夹。
    pub(super) fn needs_decision(&self) -> bool {
        self.captures.waiting.is_some() || self.captures.folders.is_some()
    }

    /// 最近一次收藏的结果，供收藏小窗显示。
    pub(super) fn capture_status(&self) -> Option<SharedString> {
        if self.captures.report.is_none() {
            return self.notice.clone();
        }
        let job = self.captures.jobs.first()?;
        Some(match (&job.error, &job.saved) {
            (Some(error), _) => error.clone().into(),
            (None, Some(path)) => format!("已保存：{}", name(path)).into(),
            (None, None) => "正在保存…".into(),
        })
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

    /// 先登记全部任务再逐个保存，中途退出时下次启动会继续。
    fn save(
        &mut self,
        inbox: PathBuf,
        placed: Vec<Placed>,
        skipped: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.captures.store.clone() else {
            return self.show_notice("无法记录收藏任务，没有保存".into(), cx);
        };
        self.captures.report = Some(Report {
            jobs: HashSet::new(),
            skipped: skipped.into_iter().map(Into::into).collect(),
            accepted: false,
        });
        cx.spawn(async move |this, cx| {
            let (jobs, errors) = cx
                .background_spawn(async move {
                    let (mut jobs, mut errors) = (Vec::new(), Vec::new());
                    for Placed { folder, item } in placed {
                        match store.accept(&inbox, folder, item) {
                            Ok(job) => jobs.push(job),
                            Err(error) => errors.push(error.to_string().into()),
                        }
                    }
                    (jobs, errors)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(report) = &mut this.captures.report {
                    report.jobs.extend(jobs.iter().map(|job| job.id.clone()));
                    report.skipped.extend(errors);
                    report.accepted = true;
                }
                this.captures.jobs.splice(0..0, jobs.into_iter().rev());
                this.run_jobs(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// 打开任务目录，并继续上次没有完成的任务。
    pub(super) fn resume_jobs(&mut self, cx: &mut Context<Self>) {
        let store = match Store::open(&self.data_directory) {
            Ok(store) => Arc::new(store),
            Err(error) => return self.show_notice(error.to_string(), cx),
        };
        self.captures.store = Some(store.clone());
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { store.load() }).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((jobs, errors)) => {
                        this.captures.jobs.extend(jobs);
                        if !errors.is_empty() {
                            let errors: Vec<_> = errors.iter().map(ToString::to_string).collect();
                            this.show_notice(errors.join("\n"), cx);
                        }
                    }
                    Err(error) => this.show_notice(error.to_string(), cx),
                }
                this.run_jobs(cx);
            });
        })
        .detach();
    }

    fn run_jobs(&mut self, cx: &mut Context<Self>) {
        self.refresh_inbox_suggestions(cx);
        cx.notify();
        let Some(store) = self.captures.store.clone() else {
            return;
        };
        // 从旧到新，先收藏的先保存。
        while self.captures.running.len() < MAX_RUNNING {
            let running = &self.captures.running;
            let next = self
                .captures
                .jobs
                .iter()
                .rev()
                .find(|job| !job.is_finished() && !running.contains_key(&job.id));
            let Some(mut job) = next.cloned() else { return };
            let cancelled = Arc::new(AtomicBool::new(false));
            self.captures
                .running
                .insert(job.id.clone(), cancelled.clone());
            let store = store.clone();
            cx.spawn(async move |this, cx| {
                let (job, result) = cx
                    .background_spawn(async move {
                        let result = store.run(&mut job, &cancelled);
                        (job, result)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| this.finish_job(job, result, cx));
            })
            .detach();
        }
    }

    fn finish_job(&mut self, job: Job, result: tenon_core::Result<()>, cx: &mut Context<Self>) {
        self.captures.running.remove(&job.id);
        let recorded = result.is_ok();
        if let Err(error) = result {
            self.show_notice(format!("{error}；重启后会重新核对这项收藏"), cx);
        }
        if let Some(known) = self.job_mut(&job.id) {
            *known = job;
            if !recorded {
                known.state = State::Failed;
                known.error = Some("无法记录任务状态".into());
            }
        }
        self.run_jobs(cx);
    }

    fn job_mut(&mut self, id: &str) -> Option<&mut Job> {
        self.captures.jobs.iter_mut().find(|job| job.id == id)
    }

    /// 取消、重试或移除一个任务。
    pub(super) fn change_job(&mut self, id: &str, change: Change, cx: &mut Context<Self>) {
        if change == Change::Cancel
            && let Some(cancelled) = self.captures.running.get(id)
        {
            cancelled.store(true, Ordering::Relaxed);
            return;
        }
        let Some(store) = self.captures.store.clone() else {
            return;
        };
        let Some(job) = self.job_mut(id) else { return };
        let result = match change {
            Change::Cancel => {
                job.state = State::Cancelled;
                store.save(job)
            }
            Change::Retry => store.retry(job),
            Change::Remove => store.remove(job),
        };
        if change == Change::Remove && result.is_ok() {
            self.captures.jobs.retain(|job| job.id != id);
        }
        if let Err(error) = result {
            self.show_notice(error.to_string(), cx);
        }
        self.run_jobs(cx);
    }

    /// 失败的任务可能存有唯一的一份内容，只能逐个移除。
    fn clear_jobs(&mut self, cx: &mut Context<Self>) {
        let finished: Vec<_> = self
            .captures
            .jobs
            .iter()
            .filter(|job| matches!(job.state, State::Done | State::Cancelled))
            .map(|job| job.id.clone())
            .collect();
        for id in finished {
            self.change_job(&id, Change::Remove, cx);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Change {
    Cancel,
    Retry,
    Remove,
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
            let icon_bg = if active {
                theme.primary.opacity(0.14)
            } else {
                theme.muted
            };
            let icon_fg = if active {
                theme.primary
            } else {
                theme.muted_foreground
            };
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2p5()
                .p_6()
                .rounded(px(14.))
                .border_2()
                .border_dashed()
                .shadow_lg()
                .border_color(if active { theme.primary } else { theme.border })
                .bg(if active {
                    theme.primary.opacity(0.08)
                } else {
                    theme.title_bar.opacity(0.55)
                })
                .child(
                    div()
                        .size_10()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(icon_bg)
                        .child(Icon::new(LucideName::Download).text_color(icon_fg)),
                )
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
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
        let jobs = self.captures.jobs.iter();
        let jobs: Vec<_> = jobs.filter(|job| report.jobs.contains(&job.id)).collect();
        let finished = report.accepted && jobs.iter().all(|job| job.is_finished());
        let saved: Vec<_> = jobs
            .iter()
            .filter_map(|job| job.article.as_ref().or(job.saved.as_ref()))
            .collect();
        let extracting = jobs.iter().any(|job| job.state == State::Extracting);
        let summary: SharedString = match saved.as_slice() {
            [_] if extracting && jobs.len() == 1 => "已保存链接，正在获取正文…".into(),
            _ if !finished && jobs.len() > 1 => {
                format!("正在保存… {} / {}", saved.len(), jobs.len()).into()
            }
            _ if !finished => "正在保存…".into(),
            [] => "没有保存任何文件".into(),
            [path] => format!("已保存到收件箱：{}", name(path)).into(),
            paths => format!("已保存到收件箱：{} 个文件", paths.len()).into(),
        };
        let failures = jobs.iter().filter_map(|job| {
            let error = job.error.as_ref()?;
            Some(format!("{}：{error}", job.name).into())
        });
        let failed: Vec<SharedString> = report.skipped.iter().cloned().chain(failures).collect();
        let more = failed.len().saturating_sub(5);
        let failed = failed
            .into_iter()
            .take(5)
            .map(|error| div().text_color(cx.theme().muted_foreground).child(error));
        let saved = saved
            .last()
            .map(|path| (*path).clone())
            .filter(|_| finished);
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

impl Tenon {
    /// 主页中的任务：未完成与失败的在前，其余从新到旧。
    pub(super) fn render_jobs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.captures.jobs.is_empty() {
            return None;
        }
        let jobs = &self.captures.jobs;
        let count = jobs.len();
        let rows: Vec<_> = self
            .captures
            .shown()
            .enumerate()
            .map(|(index, job)| self.render_job(index, job, cx).into_any_element())
            .collect();
        let hidden = jobs.len().saturating_sub(MAX_SHOWN);
        let clear = Button::new("clear-jobs")
            .tooltip("不影响收件箱中的文件；失败的任务会保留")
            .on_click(cx.listener(|this, _, _, cx| this.clear_jobs(cx)));
        let (muted, border) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.border)
        };
        let content = surface::card(cx)
            .overflow_hidden()
            .children(rows)
            .when(hidden > 0, |this| {
                let text = format!("另有 {hidden} 项，在收件箱中查看");
                this.child(
                    div()
                        .px_3()
                        .py_2()
                        .border_t_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(muted)
                        .child(text),
                )
            });
        Some(section_with_count("收藏", count, clear, content, cx).into_any_element())
    }

    fn render_job(&self, index: usize, job: &Job, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border, danger) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.border, theme.danger)
        };
        let running = self.captures.running.contains_key(&job.id);
        let (badge_label, badge_tone, detail): (&'static str, Tone, Option<SharedString>) =
            match job.state {
                State::Failed => ("失败", Tone::Danger, job.error.clone().map(Into::into)),
                State::Cancelled if job.saved.is_some() => {
                    ("已取消", Tone::Neutral, Some("已保存链接".into()))
                }
                State::Cancelled => ("已取消", Tone::Neutral, None),
                State::Done => (
                    "已保存",
                    Tone::Success,
                    Some(elapsed(now().saturating_sub(job.created)).into()),
                ),
                State::Extracting => ("获取正文中…", Tone::Primary, Some("已保存链接".into())),
                _ if running => ("保存中…", Tone::Primary, None),
                _ => ("等待中", Tone::Neutral, None),
            };
        let button = |label: &'static str, change: Change| {
            let id = job.id.clone();
            Button::new((label, index))
                .debug_selector(move || format!("{label}-{index}"))
                .ghost()
                .xsmall()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.change_job(&id, change, cx)))
        };
        let saved = job.article.clone().or_else(|| job.saved.clone());
        let is_link = job.state == State::Extracting
            || job.article.is_none()
                && job
                    .saved
                    .as_deref()
                    .is_some_and(|path| path.to_string_lossy().to_lowercase().ends_with(".url"));
        let icon: AnyElement = if is_link {
            Icon::new(LucideName::Link)
                .small()
                .flex_none()
                .text_color(muted)
                .into_any_element()
        } else {
            Icon::new(IconName::FileText)
                .small()
                .flex_none()
                .text_color(muted)
                .into_any_element()
        };
        let title = saved.as_deref().map_or(job.name.clone(), name);
        let detail_color = if job.state == State::Failed {
            danger
        } else {
            muted
        };
        h_flex()
            .px_3()
            .py_2p5()
            .gap_3()
            .items_center()
            .when(index > 0, |this| this.border_t_1().border_color(border))
            .child(icon)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(surface::badge(badge_label, badge_tone, cx))
                    .children(detail.map(|text| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(detail_color)
                            .child(text)
                    })),
            )
            .children(self.inbox_button(index, job, cx))
            .when_some(saved, |this, path| {
                let shown = path.clone();
                this.child(
                    Button::new(("job-open", index))
                        .ghost()
                        .xsmall()
                        .label("打开")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_read_only(&path, window, cx);
                        })),
                )
                .child(
                    Button::new(("job-reveal", index))
                        .ghost()
                        .xsmall()
                        .label("显示位置")
                        .on_click(move |_, _, cx| cx.reveal_path(&shown)),
                )
            })
            .when(!job.is_finished(), |this| {
                this.child(button("取消", Change::Cancel))
            })
            .when(
                matches!(job.state, State::Failed | State::Cancelled),
                |this| {
                    this.child(button("重试", Change::Retry))
                        .child(button("移除", Change::Remove))
                },
            )
    }
}

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::Input,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::{
    organize::Scope,
    workspace::{EntryKind, Workspace},
};

use crate::surface::{Tone, card, count_pill, section_heading};

use super::{Organizer, OrganizerEvent, Page, action};

/// 选择界面最多列出的条目与层数；更深的内容由“包含子文件夹”覆盖。
const MAX_CHOICES: usize = 500;
const MAX_DEPTH: usize = 4;
const INDENT: Pixels = px(16.);

struct Choice {
    path: PathBuf,
    is_directory: bool,
}

/// 可以选择的文件夹与笔记，以及界面上展开的文件夹。
#[derive(Default)]
pub(super) struct Choices {
    items: Vec<Choice>,
    /// 还有没列出的内容。
    limited: bool,
    expanded: HashSet<(Role, PathBuf)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Role {
    Source,
    Excluded,
    Target,
}

/// 只列出名称，不读取内容。超过上限时优先保留文件夹。
fn list_choices(workspace: &Workspace) -> Choices {
    fn visit(workspace: &Workspace, directory: &Path, depth: usize, found: &mut Choices) {
        let Ok(entries) = workspace.list(&workspace.root().join(directory)) else {
            return;
        };
        for entry in entries {
            let path = directory.join(entry.name);
            let is_directory = entry.kind == EntryKind::Directory;
            if is_directory || entry.kind == EntryKind::Markdown {
                found.items.push(Choice {
                    path: path.clone(),
                    is_directory,
                });
            }
            if is_directory && depth + 1 < MAX_DEPTH {
                visit(workspace, &path, depth + 1, found);
            } else if is_directory {
                found.limited = true;
            }
        }
    }
    let mut found = Choices::default();
    visit(workspace, Path::new(""), 0, &mut found);
    found.limited |= found.items.len() > MAX_CHOICES;
    let folders = found.items.iter().filter(|item| item.is_directory).count();
    let mut notes = MAX_CHOICES.saturating_sub(folders);
    found.items.retain(|choice| {
        choice.is_directory || notes.checked_sub(1).map(|left| notes = left).is_some()
    });
    found.items.truncate(MAX_CHOICES);
    found
}

impl Choices {
    /// 已选的深层条目所在的文件夹先展开，避免选择不可见。
    fn reveal_selected(&mut self, scope: &Scope) {
        let sources = scope
            .sources
            .iter()
            .map(|source| (Role::Source, &source.path));
        let targets = scope
            .targets
            .iter()
            .map(|target| (Role::Target, &target.path));
        for (role, path) in sources.chain(targets) {
            let folders = path
                .ancestors()
                .skip(1)
                .filter(|path| *path != Path::new(""));
            self.expanded
                .extend(folders.map(|folder| (role, folder.to_owned())));
        }
    }

    fn is_shown(&self, path: &Path, role: Role) -> bool {
        path.ancestors()
            .skip(1)
            .filter(|folder| *folder != Path::new(""))
            .all(|folder| self.expanded.contains(&(role, folder.to_owned())))
    }

    fn has_children(&self, folder: &Path, role: Role) -> bool {
        self.items.iter().any(|item| {
            item.path.parent() == Some(folder) && (role == Role::Source || item.is_directory)
        })
    }
}

impl Organizer {
    pub(super) fn load_choices(&mut self, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        cx.spawn(async move |this, cx| {
            let mut choices = cx
                .background_spawn(async move { list_choices(&workspace) })
                .await;
            let _ = this.update(cx, |this, cx| {
                choices.expanded = std::mem::take(&mut this.choices.expanded);
                choices.reveal_selected(&this.scope);
                this.choices = choices;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_setup(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let recursive = self.scope.sources.iter().any(|source| source.recursive);
        let query = self.filter.read(cx).value().trim().to_lowercase();
        let list = |role: Role, cx: &mut Context<Self>| {
            self.choices
                .items
                .iter()
                .filter(|choice| match role {
                    Role::Source if !query.is_empty() => choice
                        .path
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&query),
                    Role::Source => self.choices.is_shown(&choice.path, role),
                    Role::Target => {
                        choice.is_directory && self.choices.is_shown(&choice.path, role)
                    }
                    Role::Excluded => {
                        choice.is_directory
                            && self.scope.sources.iter().any(|source| {
                                source.path != choice.path && choice.path.starts_with(&source.path)
                            })
                    }
                })
                .map(|choice| {
                    let flat = role == Role::Excluded || role == Role::Source && !query.is_empty();
                    self.render_choice(choice, role, flat, cx)
                        .into_any_element()
                })
                .collect::<Vec<_>>()
        };
        let sources = list(Role::Source, cx);
        let targets = list(Role::Target, cx);
        let excluded = if recursive {
            list(Role::Excluded, cx)
        } else {
            Vec::new()
        };
        let planned: Vec<_> = self
            .scope
            .targets
            .iter()
            .filter(|target| {
                target.new
                    && !self
                        .choices
                        .items
                        .iter()
                        .any(|item| item.path == target.path)
            })
            .map(|target| {
                let id = target.id.clone();
                h_flex().w_full().pl(px(24.)).child(
                    Checkbox::new(SharedString::from(format!("new-{id}")))
                        .small()
                        .label(format!("{}（移动时新建）", target.path.display()))
                        .checked(true)
                        .on_click(cx.listener(move |this, _: &bool, _, cx| {
                            this.scope.remove_target(&id);
                            this.save_scope(cx);
                        })),
                )
            })
            .collect();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let header_bg = theme.title_bar.opacity(0.6);
        let border = theme.border;
        let fg = theme.foreground;
        let pane = |icon: IconName, title: &'static str, count: usize, body: Div| {
            card(cx)
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .bg(header_bg)
                        .border_b_1()
                        .border_color(border)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .min_w_0()
                                .child(Icon::new(icon).xsmall().flex_none().text_color(muted))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(title),
                                ),
                        )
                        .child(count_pill(count, Tone::Neutral, cx)),
                )
                .child(body.p_3().gap_1p5())
        };
        let empty = |text: &'static str| div().text_sm().text_color(muted).py_1().child(text);
        v_flex()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(header_bg)
                    .border_1()
                    .border_color(border)
                    .text_sm()
                    .text_color(muted)
                    .child(Icon::new(IconName::Info).xsmall().flex_none())
                    .child(
                        div()
                            .min_w_0()
                            .child("选择要整理的内容，以及可能归入的文件夹。只读取所选范围内的文件名、标题与已有标签；这里的选择不会移动文件。"),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_start()
                    .child(pane(
                        IconName::Folder,
                        "待整理来源",
                        self.scope.sources.len(),
                        v_flex()
                            .child(Input::new(&self.filter).small())
                            .when(sources.is_empty(), |this| {
                                this.child(empty("没有匹配的文件夹或笔记"))
                            })
                            .children(sources),
                    ))
                    .child(pane(
                        IconName::FolderOpen,
                        "归入目标文件夹",
                        self.scope.targets.len(),
                        v_flex()
                            .when(targets.is_empty(), |this| this.child(empty("没有文件夹")))
                            .children(targets)
                            .children(planned)
                            .child(
                                h_flex()
                                    .w_full()
                                    .pt_1()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .debug_selector(|| "organizer/new-folder".into())
                                            .flex_1()
                                            .child(Input::new(&self.folder).small()),
                                    )
                                    .child(
                                        action("add-folder", "添加")
                                            .outline()
                                            .icon(IconName::Plus)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.add_folder(window, cx)
                                            })),
                                    ),
                            ),
                    )),
            )
            .child(
                card(cx).w_full().px_3().py_2().child(
                    Checkbox::new("recursive")
                        .small()
                        .label("包含来源的子文件夹（目标文件夹除外）")
                        .checked(recursive)
                        .disabled(self.scope.sources.is_empty())
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            for source in &mut this.scope.sources {
                                source.recursive = *checked;
                            }
                            this.scope.revision += 1;
                            this.save_scope(cx);
                        })),
                ),
            )
            .when(!excluded.is_empty(), |this| {
                this.child(section_heading(
                    "排除",
                    Some(excluded.len()),
                    Tone::Neutral,
                    cx,
                ))
                .child(card(cx).w_full().p_3().gap_1().children(excluded))
            })
            .when(self.choices.items.len() == MAX_CHOICES, |this| {
                this.child(empty("内容较多，只列出前 500 项"))
            })
            .child(self.render_data(cx))
    }

    /// 只加入目标，移动笔记时才新建。
    pub(super) fn add_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.folder.read(cx).value();
        match self.scope.add_new_target(&self.workspace, &text) {
            Ok(()) => {
                self.folder
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.save_scope(cx);
            }
            Err(message) => cx.emit(OrganizerEvent::Failed(message.into())),
        }
    }

    /// 固定在底部，文件夹再多也不需要滚动。
    pub(super) fn render_setup_footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let notes = self
            .choices
            .items
            .iter()
            .filter(|choice| !choice.is_directory && self.scope.allows(&choice.path))
            .count();
        let more = if self.choices.limited { "至少 " } else { "" };
        let summary = format!(
            "已选 {} 个来源（{more}{notes} 篇）→ {} 个目标",
            self.scope.sources.len(),
            self.scope.targets.len()
        );
        let theme = cx.theme();
        let footer_bg = theme.title_bar.opacity(0.75);
        h_flex()
            .w_full()
            .flex_none()
            .items_center()
            .gap_2()
            .px_4()
            .py_2p5()
            .bg(footer_bg)
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(summary),
            )
            .child(
                action("start", "开始整理")
                    .primary()
                    .disabled(!self.scope.is_ready())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.page = Page::Notes;
                        this.scan(cx);
                    })),
            )
    }

    /// `flat` 时显示完整的相对路径，否则按层级缩进。
    fn render_choice(
        &self,
        choice: &Choice,
        role: Role,
        flat: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let path = choice.path.clone();
        let text = path.display().to_string();
        let kind = match role {
            Role::Source => "source",
            Role::Excluded => "excluded",
            Role::Target => "target",
        };
        let target = self
            .scope
            .targets
            .iter()
            .find(|target| target.path == path)
            .map(|target| target.id.clone());
        let (checked, conflict) = match role {
            Role::Source => (
                self.scope.sources.iter().any(|source| source.path == path),
                self.scope
                    .targets
                    .iter()
                    .any(|target| path.starts_with(&target.path)),
            ),
            Role::Excluded => (self.scope.excluded.contains(&path), false),
            Role::Target => (
                target.is_some(),
                self.scope
                    .sources
                    .iter()
                    .any(|source| source.path.starts_with(&path)),
            ),
        };
        let selector = format!("organizer/{kind}/{text}");
        let name = match path.file_name() {
            Some(name) if !flat => name.to_string_lossy().into_owned(),
            _ => text.clone(),
        };
        let depth = path.components().count().saturating_sub(1);
        let folds = !flat && choice.is_directory && self.choices.has_children(&path, role);
        let expanded = self.choices.expanded.contains(&(role, path.clone()));
        h_flex()
            .w_full()
            .gap_1()
            .when(!flat, |this| this.pl(INDENT * depth as f32))
            .when(!flat, |this| {
                let folder = (role, path.clone());
                this.child(div().size_5().flex_none().when(folds, |this| {
                    let selector = format!("organizer/expand-{kind}/{text}");
                    this.child(
                        Button::new(SharedString::from(selector.clone()))
                            .ghost()
                            .xsmall()
                            .debug_selector(move || selector.clone())
                            .icon(if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.choices.expanded.remove(&folder) {
                                    this.choices.expanded.insert(folder.clone());
                                }
                                cx.notify();
                            })),
                    )
                }))
            })
            .child(
                div()
                    .min_w_0()
                    .debug_selector(move || selector.clone())
                    .child(
                        Checkbox::new(SharedString::from(format!("{kind}-{text}")))
                            .small()
                            .label(name)
                            .checked(checked)
                            // 同一文件夹不能既是来源又是目标；已有的冲突仍可取消。
                            .disabled(conflict && !checked)
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                let recursive =
                                    this.scope.sources.iter().any(|source| source.recursive);
                                match (role, *checked) {
                                    (Role::Target, true) => {
                                        this.scope.add_target(&path);
                                    }
                                    (Role::Target, false) => {
                                        if let Some(id) = &target {
                                            this.scope.remove_target(id);
                                        }
                                    }
                                    (Role::Source, true) => {
                                        this.scope.set_source(&path, recursive);
                                    }
                                    (Role::Source, false) => this.scope.remove_source(&path),
                                    (Role::Excluded, excluded) => {
                                        this.scope.set_excluded(&path, excluded);
                                    }
                                }
                                this.save_scope(cx);
                            })),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::fs;

    use super::*;

    #[test]
    fn folders_stay_selectable_next_to_many_notes() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        for name in ["a", "b"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        for number in 0..=MAX_CHOICES {
            fs::write(root.join(format!("a/{number}.md")), "").unwrap();
        }
        let workspace = Workspace::open(root, Vec::new()).unwrap();
        let Choices {
            items: choices,
            limited,
            ..
        } = list_choices(&workspace);
        assert!(limited);
        assert_eq!(choices.len(), MAX_CHOICES);
        assert!(choices.iter().any(|choice| choice.path == Path::new("b")));
    }
}

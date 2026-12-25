use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, button::ButtonVariants as _,
        checkbox::Checkbox, h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::workspace::{EntryKind, Workspace};

use super::{Organizer, Page, action, section};

/// 选择界面最多列出的条目与层数；更深的内容由“包含子文件夹”覆盖。
const MAX_CHOICES: usize = 500;
const MAX_DEPTH: usize = 4;

pub(super) struct Choice {
    path: PathBuf,
    is_directory: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Source,
    Excluded,
    Target,
}

/// 只列出名称，不读取内容。超过上限时优先保留文件夹。
fn list_choices(workspace: &Workspace) -> Vec<Choice> {
    fn visit(workspace: &Workspace, directory: &Path, depth: usize, found: &mut Vec<Choice>) {
        let Ok(entries) = workspace.list(&workspace.root().join(directory)) else {
            return;
        };
        for entry in entries {
            let path = directory.join(entry.name);
            let is_directory = entry.kind == EntryKind::Directory;
            if is_directory || entry.kind == EntryKind::Markdown {
                found.push(Choice {
                    path: path.clone(),
                    is_directory,
                });
            }
            if is_directory && depth + 1 < MAX_DEPTH {
                visit(workspace, &path, depth + 1, found);
            }
        }
    }
    let mut found = Vec::new();
    visit(workspace, Path::new(""), 0, &mut found);
    let folders = found.iter().filter(|choice| choice.is_directory).count();
    let mut notes = MAX_CHOICES.saturating_sub(folders);
    found.retain(|choice| {
        choice.is_directory || notes.checked_sub(1).map(|left| notes = left).is_some()
    });
    found.truncate(MAX_CHOICES);
    found
}

impl Organizer {
    pub(super) fn load_choices(&mut self, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        cx.spawn(async move |this, cx| {
            let choices = cx
                .background_spawn(async move { list_choices(&workspace) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.choices = choices;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_setup(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let recursive = self.scope.sources.iter().any(|source| source.recursive);
        let list = |role: Role, cx: &mut Context<Self>| {
            self.choices
                .iter()
                .filter(|choice| match role {
                    Role::Source => true,
                    Role::Target => choice.is_directory,
                    Role::Excluded => {
                        choice.is_directory
                            && self.scope.sources.iter().any(|source| {
                                source.path != choice.path && choice.path.starts_with(&source.path)
                            })
                    }
                })
                .map(|choice| self.render_choice(choice, role, cx).into_any_element())
                .collect::<Vec<_>>()
        };
        let sources = list(Role::Source, cx);
        let targets = list(Role::Target, cx);
        let excluded = if recursive {
            list(Role::Excluded, cx)
        } else {
            Vec::new()
        };
        let muted = cx.theme().muted_foreground;
        v_flex()
            .w_full()
            .gap_2()
            .child("选择要整理的文件夹或笔记，以及它们可能归入的文件夹。只读取所选范围内的文件名、标题与已有标签。")
            .child(section("来源"))
            .children(sources)
            .child(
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
            )
            .when(!excluded.is_empty(), |this| {
                this.child(section("排除")).children(excluded)
            })
            .child(section("目标"))
            .children(targets)
            .when(self.choices.len() == MAX_CHOICES, |this| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(format!("只列出前 {MAX_CHOICES} 项")),
                )
            })
            .child(
                h_flex().pt_3().child(
                    action("start", "开始")
                        .primary()
                        .disabled(!self.scope.is_ready())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = Page::Notes;
                            this.scan(cx);
                        })),
                ),
            )
            .child(self.render_data(cx))
    }

    fn render_choice(
        &self,
        choice: &Choice,
        role: Role,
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
        let checked = match role {
            Role::Source => self.scope.sources.iter().any(|source| source.path == path),
            Role::Excluded => self.scope.excluded.contains(&path),
            Role::Target => target.is_some(),
        };
        let selector = format!("organizer/{kind}/{text}");
        div().debug_selector(move || selector.clone()).child(
            Checkbox::new(SharedString::from(format!("{kind}-{text}")))
                .small()
                .label(if choice.is_directory {
                    format!("{text}\\")
                } else {
                    text
                })
                .checked(checked)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    let recursive = this.scope.sources.iter().any(|source| source.recursive);
                    match (role, *checked) {
                        (Role::Target, true) => {
                            this.scope.add_target(&path);
                        }
                        (Role::Target, false) => {
                            if let Some(id) = &target {
                                this.scope.remove_target(id);
                            }
                        }
                        (Role::Source, true) => this.scope.set_source(&path, recursive),
                        (Role::Source, false) => this.scope.remove_source(&path),
                        (Role::Excluded, excluded) => this.scope.set_excluded(&path, excluded),
                    }
                    this.save_scope(cx);
                })),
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
        let choices = list_choices(&workspace);
        assert_eq!(choices.len(), MAX_CHOICES);
        assert!(choices.iter().any(|choice| choice.path == Path::new("b")));
    }
}

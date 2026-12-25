use std::{collections::BTreeSet, path::PathBuf};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::organize::{Collection, Filter};

use crate::surface::{Tone, card, section_heading, soft_card};

use super::{Organizer, OrganizerEvent, action, page};

/// 当前集合中的笔记，以及虚拟列表的滚动位置。
pub(super) struct Members {
    collection: Option<usize>,
    paths: Vec<PathBuf>,
    list: ListState,
}

impl Default for Members {
    fn default() -> Self {
        Self {
            collection: None,
            paths: Vec::new(),
            list: ListState::new(2, ListAlignment::Top, px(400.)),
        }
    }
}

impl Members {
    fn update(&mut self, collection: Option<usize>, paths: Vec<PathBuf>) {
        if collection != self.collection {
            self.list.reset(paths.len() + 2);
        } else if paths != self.paths {
            // 只替换中间改变的部分，滚动位置不变。
            let same = |(a, b): &(&PathBuf, &PathBuf)| a == b;
            let start = self.paths.iter().zip(&paths).take_while(same).count();
            let (old, new) = (&self.paths[start..], &paths[start..]);
            let end = old
                .iter()
                .rev()
                .zip(new.iter().rev())
                .take_while(same)
                .count();
            self.list
                .splice(start + 1..self.paths.len() - end + 1, new.len() - end);
        }
        self.collection = collection;
        self.paths = paths;
    }
}

impl Organizer {
    fn create_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.records.collections.push(Collection {
            name,
            filter: Filter {
                heading: self.heading.read(cx).value().trim().to_owned(),
                ..Filter::default()
            },
            ..Collection::default()
        });
        self.collection = Some(self.records.collections.len() - 1);
        for input in [&self.name, &self.heading] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.save_records(cx);
    }

    fn edit_filter(&mut self, edit: impl FnOnce(&mut Filter), cx: &mut Context<Self>) {
        if let Some(collection) = self
            .collection
            .and_then(|index| self.records.collections.get_mut(index))
        {
            edit(&mut collection.filter);
            self.save_records(cx);
        }
    }

    /// 整页是一个虚拟列表：第一项是筛选条件，随后每篇笔记一项，最后是删除按钮。
    pub(super) fn render_collections(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let chosen = self
            .collection
            .and_then(|index| Some((index, self.records.collections.get(index)?)));
        let members = chosen.map_or_else(Vec::new, |(_, collection)| {
            self.index
                .notes
                .iter()
                .filter(|(path, note)| collection.contains(path, note, self.records.outcome(path)))
                .map(|(path, _)| path.clone())
                .collect()
        });
        self.members.update(self.collection, members);
        list(
            self.members.list.clone(),
            cx.processor(|this, item: usize, _, cx| {
                let content = match (item.checked_sub(1), this.collection) {
                    (None, _) => this.render_collection_header(cx).into_any_element(),
                    (Some(row), Some(index)) => match this.members.paths.get(row) {
                        Some(path) => this.render_member(index, path.clone(), cx),
                        None => this.render_delete_collection(index, cx).into_any_element(),
                    },
                    _ => Empty.into_any_element(),
                };
                div()
                    .w_full()
                    .px_4()
                    .when(item == 0, |this| this.pt_4())
                    .child(page(content))
                    .into_any_element()
            }),
        )
        .size_full()
    }

    fn render_collection_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = self
            .collection
            .and_then(|index| self.records.collections.get(index));
        let tabs: Vec<_> = self
            .records
            .collections
            .iter()
            .enumerate()
            .map(|(index, collection)| {
                let name = collection.name.clone();
                let selected = self.collection == Some(index);
                Button::new(("collection", index))
                    .small()
                    .outline()
                    .debug_selector(move || format!("organizer/collection/{name}"))
                    .label(collection.name.clone())
                    .selected(selected)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.collection = Some(index);
                        cx.notify();
                    }))
            })
            .collect();
        v_flex()
            .w_full()
            .gap_2()
            .child(self.render_progress(cx))
            .child(
                card(cx).w_full().p_3().gap_2().child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .debug_selector(|| "organizer/collection-name".into())
                                .child(Input::new(&self.name).small()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .debug_selector(|| "organizer/collection-heading".into())
                                .child(Input::new(&self.heading).small()),
                        )
                        .child(
                            action("create-collection", "新建集合")
                                .primary()
                                .icon(IconName::Plus)
                                .disabled(self.name.read(cx).value().trim().is_empty())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.create_collection(window, cx);
                                })),
                        ),
                ),
            )
            .when(!tabs.is_empty(), |this| {
                this.child(h_flex().w_full().flex_wrap().gap_1p5().children(tabs))
            })
            .children(
                chosen.map(|collection| self.render_filter(collection, cx).into_any_element()),
            )
    }

    fn render_filter(
        &self,
        collection: &Collection,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let filter = &collection.filter;
        let muted = cx.theme().muted_foreground;
        let status = |name: &'static str, label: &'static str, value: Option<bool>| {
            action(name, label)
                .xsmall()
                .outline()
                .selected(filter.confirmed == value)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_filter(|filter| filter.confirmed = value, cx);
                }))
        };
        let toggles = |kind: &'static str, items: Vec<(String, String, bool)>| {
            items
                .into_iter()
                .map(|(value, label, selected)| {
                    let selector = format!("organizer/{kind}/{label}");
                    Button::new(SharedString::from(format!("{kind}-{value}")))
                        .outline()
                        .xsmall()
                        .debug_selector(move || selector.clone())
                        .label(label)
                        .selected(selected)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_filter(
                                |filter| {
                                    if kind == "filter-directory" {
                                        let path = PathBuf::from(&value);
                                        if !filter.directories.contains(&path) {
                                            filter.directories.push(path);
                                        } else {
                                            filter.directories.retain(|known| *known != path);
                                        }
                                        return;
                                    }
                                    let list = match kind {
                                        "filter-tag" => &mut filter.tags,
                                        _ => &mut filter.targets,
                                    };
                                    match list.iter().position(|known| *known == value) {
                                        Some(index) => {
                                            list.remove(index);
                                        }
                                        None => list.push(value.clone()),
                                    }
                                },
                                cx,
                            );
                        }))
                })
                .collect::<Vec<_>>()
        };
        let targets: Vec<_> = self
            .scope
            .targets
            .iter()
            .map(|target| {
                (
                    target.id.clone(),
                    target.name.clone(),
                    filter.targets.contains(&target.id),
                )
            })
            .collect();
        let directories: BTreeSet<_> = self
            .index
            .notes
            .keys()
            .filter_map(|path| path.parent())
            .filter(|path| !path.as_os_str().is_empty())
            .chain(filter.directories.iter().map(PathBuf::as_path))
            .collect();
        let directories: Vec<_> = directories
            .into_iter()
            .take(40)
            .map(|path| {
                let text = path.display().to_string();
                (
                    text.clone(),
                    format!("{text}\\"),
                    filter.directories.iter().any(|known| known == path),
                )
            })
            .collect();
        let mut tags: Vec<_> = self
            .index
            .notes
            .values()
            .flat_map(|note| note.tags.iter().map(|tag| tag.text.clone()))
            .chain(filter.tags.iter().cloned())
            .collect();
        tags.sort();
        tags.dedup();
        tags.truncate(40);
        let tags: Vec<_> = tags
            .into_iter()
            .map(|tag| (tag.clone(), format!("#{tag}"), filter.tags.contains(&tag)))
            .collect();
        let filter_row = |label: &'static str, controls: Vec<Button>| {
            h_flex()
                .w_full()
                .items_center()
                .flex_wrap()
                .gap_1p5()
                .text_xs()
                .child(div().w(px(36.)).flex_none().text_color(muted).child(label))
                .children(controls)
        };
        let has_directories = !directories.is_empty();
        let has_targets = !targets.is_empty();
        let has_tags = !tags.is_empty();
        v_flex()
            .w_full()
            .gap_1p5()
            .child(
                soft_card(cx)
                    .w_full()
                    .p_3()
                    .gap_2()
                    .when(!filter.heading.is_empty(), |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("标题包含“{}”", filter.heading)),
                        )
                    })
                    .child(filter_row(
                        "状态",
                        vec![
                            status("any-status", "全部", None),
                            status("unconfirmed", "待判断", Some(false)),
                            status("confirmed", "已确认", Some(true)),
                        ],
                    ))
                    .when(has_directories, |this| {
                        this.child(filter_row("目录", toggles("filter-directory", directories)))
                    })
                    .when(has_targets, |this| {
                        this.child(filter_row("目标", toggles("filter-target", targets)))
                    })
                    .when(has_tags, |this| {
                        this.child(filter_row("标签", toggles("filter-tag", tags)))
                    }),
            )
            .child(section_heading(
                "集合内笔记",
                Some(self.members.paths.len()),
                Tone::Primary,
                cx,
            ))
    }

    fn render_delete_collection(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        h_flex().pt_3().pb_4().child(
            action("delete-collection", "删除集合（不影响文件）")
                .outline()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.records.collections.remove(index);
                    this.collection = None;
                    this.save_records(cx);
                })),
        )
    }

    fn render_member(&self, index: usize, path: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let text = path.display().to_string();
        let selector = format!("organizer/remove/{text}");
        let row = self.render_note(&path, cx);
        h_flex()
            .w_full()
            .items_start()
            .gap_1p5()
            .child(div().flex_1().min_w_0().child(row))
            .child(
                div().pt_2().flex_none().child(
                    Button::new(SharedString::from(format!("remove-{text}")))
                        .ghost()
                        .xsmall()
                        .debug_selector(move || selector.clone())
                        .label("移出集合")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(collection) = this.records.collections.get_mut(index) {
                                collection.remove(&path);
                                this.save_records(cx);
                            }
                        })),
                ),
            )
            .into_any_element()
    }

    /// 导出到剪贴板；不含正文。
    pub(super) fn export(&self, cx: &mut Context<Self>) {
        match self.store.export() {
            Ok(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Err(error) => cx.emit(OrganizerEvent::Failed(error.to_string().into())),
        }
    }

    pub(super) fn render_data(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let fg = cx.theme().foreground;
        soft_card(cx)
            .w_full()
            .p_3()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child("整理数据"),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        action("open-data", "打开本机整理数据目录")
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let directory = this.store.directory();
                                if directory.is_dir() {
                                    cx.open_with_system(directory);
                                } else {
                                    cx.emit(OrganizerEvent::Failed("还没有整理数据".into()));
                                }
                            })),
                    )
                    .child(
                        action("export", "复制为 JSON")
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
                    )
                    .child(
                        action(
                            "clear",
                            if self.clearing {
                                "再按一次清除"
                            } else {
                                "清除"
                            },
                        )
                        .outline()
                        .small()
                        .tooltip("清除本工作区的范围、决定与集合，不影响笔记")
                        .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                    ),
            )
    }
}

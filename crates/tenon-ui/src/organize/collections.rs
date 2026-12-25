use std::{collections::BTreeSet, path::PathBuf};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::organize::{Collection, Filter};

use super::{Organizer, OrganizerEvent, action, section};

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

    pub(super) fn render_collections(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = self
            .collection
            .and_then(|index| Some((index, self.records.collections.get(index)?)));
        let tabs: Vec<_> = self
            .records
            .collections
            .iter()
            .enumerate()
            .map(|(index, collection)| {
                let name = collection.name.clone();
                Button::new(("collection", index))
                    .small()
                    .ghost()
                    .debug_selector(move || format!("organizer/collection/{name}"))
                    .label(collection.name.clone())
                    .selected(self.collection == Some(index))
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
                h_flex()
                    .w_full()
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
                            .disabled(self.name.read(cx).value().trim().is_empty())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.create_collection(window, cx);
                            })),
                    ),
            )
            .child(h_flex().w_full().flex_wrap().gap_1().children(tabs))
            .children(chosen.map(|(index, collection)| {
                self.render_collection(index, collection, cx)
                    .into_any_element()
            }))
    }

    fn render_collection(
        &self,
        index: usize,
        collection: &Collection,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let filter = &collection.filter;
        let members: Vec<_> = self
            .index
            .notes
            .iter()
            .filter(|(path, note)| collection.contains(path, note, self.records.outcome(path)))
            .map(|(path, _)| path.clone())
            .collect();
        let rows: Vec<_> = members
            .iter()
            .map(|path| self.render_member(index, path.clone(), cx))
            .collect();
        let status = |name: &'static str, label: &'static str, value: Option<bool>| {
            action(name, label)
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
                        .ghost()
                        .small()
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
        let targets = self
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
        let directories = directories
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
        let tags = tags
            .into_iter()
            .map(|tag| (tag.clone(), format!("#{tag}"), filter.tags.contains(&tag)))
            .collect();
        let line = || h_flex().w_full().flex_wrap().gap_1().text_sm();
        v_flex()
            .w_full()
            .gap_1()
            .when(!filter.heading.is_empty(), |this| {
                this.child(line().child(format!("标题包含“{}”", filter.heading)))
            })
            .child(
                line()
                    .child(status("any-status", "全部", None))
                    .child(status("unconfirmed", "待判断", Some(false)))
                    .child(status("confirmed", "已确认", Some(true))),
            )
            .child(line().children(toggles("filter-directory", directories)))
            .child(line().children(toggles("filter-target", targets)))
            .child(line().children(toggles("filter-tag", tags)))
            .child(section(format!("{} 篇", members.len())))
            .children(rows)
            .child(h_flex().pt_3().child(
                action("delete-collection", "删除集合（不影响文件）").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.records.collections.remove(index);
                        this.collection = None;
                        this.save_records(cx);
                    },
                )),
            ))
    }

    fn render_member(&self, index: usize, path: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let text = path.display().to_string();
        let selector = format!("organizer/remove/{text}");
        let row = self.render_note(&path, cx);
        h_flex()
            .w_full()
            .gap_1()
            .child(div().flex_1().min_w_0().child(row))
            .child(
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
        v_flex()
            .w_full()
            .gap_1()
            .child(section("整理数据"))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("保存在 {}", self.store.directory().display())),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        action("export", "复制为 JSON")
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
                        .tooltip("清除本工作区的范围、决定与集合，不影响笔记")
                        .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                    ),
            )
    }
}

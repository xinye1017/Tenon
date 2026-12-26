use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use gpui_kit::{
    component::{IconName, Sizable as _, button::Button},
    *,
};
use tenon_core::{
    jobs::{Job, State},
    organize::{InboxRules, InboxSuggestion, Store},
    workspace::{Workspace, is_markdown},
};
use tenon_ui::organize::Organizer;

use super::{Captures, MAX_SHOWN, Tenon};

#[derive(Default)]
pub(super) struct Suggestions {
    items: HashMap<String, InboxSuggestion>,
    loading: Option<Task<()>>,
}

impl Captures {
    pub(super) fn shown(&self) -> impl Iterator<Item = &Job> {
        let settled = |job: &&Job| matches!(job.state, State::Done | State::Cancelled);
        self.jobs
            .iter()
            .filter(move |job| !settled(job))
            .chain(self.jobs.iter().filter(settled))
            .take(MAX_SHOWN)
    }
}

fn markdown(job: &Job, inbox: &Path) -> Option<PathBuf> {
    let path = job.article.as_ref().or(job.saved.as_ref())?;
    (job.state == State::Done && job.inbox == inbox && is_markdown(path)).then(|| path.clone())
}

impl Tenon {
    fn inbox_root(&self, inbox: &Path) -> Option<PathBuf> {
        if let Some(session) = &self.session {
            return Some(session.workspace.root().to_owned());
        }
        self.settings
            .recent_workspaces
            .iter()
            .find(|root| inbox.starts_with(root))
            .cloned()
    }

    fn active_organizer(&self) -> Option<Entity<Organizer>> {
        self.session.as_ref()?.organizer.clone()
    }

    pub(in crate::app) fn refresh_inbox_suggestions(&mut self, cx: &mut Context<Self>) {
        self.captures.suggestions = Suggestions::default();
        if !self.on_home() {
            return;
        }
        let Some(inbox) = self.settings.inbox.clone() else {
            return;
        };
        let Some(root) = self.inbox_root(&inbox) else {
            return;
        };
        if !inbox.starts_with(&root) {
            return;
        }
        let jobs: Vec<_> = self
            .captures
            .shown()
            .filter_map(|job| Some((job.id.clone(), markdown(job, &inbox)?)))
            .collect();
        if jobs.is_empty() {
            return;
        }
        let data = self.data_directory.clone();
        let excluded = self.settings.excluded_names.clone();
        let live = self.active_organizer();
        let rules = live.as_ref().map(|view| view.read(cx).inbox_rules());
        let read = cx.background_spawn(async move {
            let workspace = Workspace::open(&root, excluded).ok()?;
            let store = Store::new(&data, &workspace);
            let (rules, records) = match rules {
                Some(rules) => (rules?, None),
                None => (InboxRules::load(&store).ok()?, Some(store.records().ok()?)),
            };
            let mut items = HashMap::new();
            for (id, path) in jobs {
                if let Some(item) = rules.suggest(&workspace, &inbox, &path)
                    && !records
                        .as_ref()
                        .is_some_and(|r| r.outcome(&item.path).is_some())
                {
                    items.insert(id, item);
                }
            }
            Some(items)
        });
        self.captures.suggestions.loading = Some(cx.spawn(async move |this, cx| {
            let Some(mut items) = read.await else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(view) = this.active_organizer() {
                    items.retain(|_, item| view.read(cx).accepts_inbox(item));
                }
                this.captures.suggestions.items = items;
                cx.notify();
            });
        }));
    }

    pub(super) fn inbox_button(
        &self,
        index: usize,
        job: &Job,
        cx: &Context<Self>,
    ) -> Option<Button> {
        let item = self.captures.suggestions.items.get(&job.id)?.clone();
        let id = job.id.clone();
        let target = item.target.path.display();
        Some(
            Button::new(("inbox-confirm", index))
                .debug_selector(move || format!("inbox-confirm-{index}"))
                .outline()
                .xsmall()
                .icon(IconName::Check)
                .label(format!("确认归类 · {}", item.target.name))
                .tooltip(format!(
                    "{} → {target}。只记录归类，不移动文件。",
                    item.reason
                ))
                .on_click(cx.listener(move |this, _, _, cx| this.confirm_capture(&id, &item, cx))),
        )
    }

    fn confirm_capture(&mut self, id: &str, item: &InboxSuggestion, cx: &mut Context<Self>) {
        if self.captures.suggestions.items.get(id) != Some(item) {
            return;
        }
        let Some(inbox) = self.settings.inbox.clone() else {
            return;
        };
        let Some(root) = self.inbox_root(&inbox) else {
            return;
        };
        let excluded = self.settings.excluded_names.clone();
        let data = self.data_directory.clone();
        let live = self
            .active_organizer()
            .map(|view| view.read(cx).inbox_rules());
        let saved = root.join(&item.path);
        let item = item.clone();
        let id = id.to_owned();
        let check = cx.background_spawn(async move {
            let workspace = Workspace::open(&root, excluded).ok()?;
            let store = Store::new(&data, &workspace);
            let rules = match live {
                Some(rules) => rules?,
                None => InboxRules::load(&store).ok()?,
            };
            let current = rules.suggest(&workspace, &inbox, &saved)?;
            Some((store, current))
        });
        cx.spawn(async move |this, cx| {
            let checked = check.await;
            let _ = this.update(cx, |this, cx| {
                if !this.on_home() || this.captures.suggestions.items.get(&id) != Some(&item) {
                    return;
                }
                let result = match checked {
                    Some((store, current)) if current == item => match this.active_organizer() {
                        Some(view) => Ok(view.update(cx, |view, cx| view.confirm_inbox(&item, cx))),
                        None => item.record(&store),
                    },
                    _ => Ok(false),
                };
                let message = match result {
                    Ok(true) => {
                        "已确认归类，文件仍在收件箱。可在“整理 → 计划”中核对移动。".to_string()
                    }
                    Ok(false) => "笔记或规则已变化，未确认。请重新核对建议。".to_string(),
                    Err(error) => error.to_string(),
                };
                this.refresh_inbox_suggestions(cx);
                this.show_notice(message, cx);
            });
        })
        .detach();
    }
}

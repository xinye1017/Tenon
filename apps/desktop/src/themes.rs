use std::{path::Path, process::Command};

use gpui_kit::{
    component::{
        IconName,
        button::{Button, ButtonVariants as _},
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    *,
};
use tenon_core::{
    settings::write_atomically,
    theme::{DEFAULT_THEME, SYSTEM_THEME, ThemeStore},
    watcher::WorkspaceWatcher,
};
use tenon_ui::theme;

/// 主题切换与热重载。加载失败时保留正在使用的主题。
pub struct Themes {
    store: ThemeStore,
    /// 用户的选择，可能是 `SYSTEM_THEME`。
    current: String,
    _watcher: Option<WorkspaceWatcher>,
    _task: Task<()>,
}

pub enum ThemesEvent {
    Selected(String),
    Reloaded,
    Failed(SharedString),
}

impl EventEmitter<ThemesEvent> for Themes {}

impl Themes {
    /// 立即应用 `current`；它无效时改用默认主题并返回原因。
    pub fn new(
        store: ThemeStore,
        current: String,
        cx: &mut Context<Self>,
    ) -> (Self, Option<SharedString>) {
        let mut notice = None;
        let mut this = Self {
            store,
            current,
            _watcher: None,
            _task: Task::ready(()),
        };
        // 先监听再读取，两者之间的修改才不会漏掉。
        let watching = this.watch(cx);
        let theme = this.store.load(this.resolved(cx)).or_else(|error| {
            notice = Some(error.to_string().into());
            this.store.load(DEFAULT_THEME)
        });
        if let Ok(loaded) = theme {
            theme::apply(&loaded, cx);
        }
        if let Err(error) = watching {
            notice.get_or_insert(format!("{error}；主题不会自动重新加载").into());
        }
        (this, notice)
    }

    /// 实际使用的主题。
    fn resolved(&self, cx: &App) -> &str {
        if self.current != SYSTEM_THEME {
            return &self.current;
        }
        match cx.window_appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => "dark",
            WindowAppearance::Light | WindowAppearance::VibrantLight => "light",
        }
    }

    /// 系统外观改变。
    pub fn appearance_changed(&mut self, cx: &mut Context<Self>) {
        if self.current == SYSTEM_THEME
            && let Ok(loaded) = self.store.load(self.resolved(cx))
        {
            theme::apply(&loaded, cx);
        }
    }

    fn watch(&mut self, cx: &mut Context<Self>) -> tenon_core::Result<()> {
        self.store.ensure_directory()?;
        let (watcher, changes) = crate::watch(self.store.directory())?;
        self._watcher = watcher;
        self._task = cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.reload(cx)).is_err() {
                    return;
                }
            }
        });
        Ok(())
    }

    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        if self.store.path(&self.current).is_none() {
            return;
        }
        match self.store.load(&self.current) {
            Ok(loaded) => {
                theme::apply(&loaded, cx);
                cx.emit(ThemesEvent::Reloaded);
            }
            Err(error) => {
                let error = error.to_string();
                self.fail(
                    format!("{}；仍在使用上一次有效的主题", error.trim_end()),
                    cx,
                );
            }
        }
    }

    pub(crate) fn select(&mut self, id: String, cx: &mut Context<Self>) {
        let previous = std::mem::replace(&mut self.current, id.clone());
        match self.store.load(self.resolved(cx)) {
            Ok(loaded) => {
                theme::apply(&loaded, cx);
                cx.emit(ThemesEvent::Selected(id));
            }
            Err(error) => {
                self.current = previous;
                self.fail(error, cx);
            }
        }
    }

    /// 内置主题先复制一份再编辑。
    fn edit(&mut self, cx: &mut Context<Self>) {
        if self.store.path(&self.current).is_none() {
            match self.store.customize(self.resolved(cx)) {
                Ok(id) => self.select(id, cx),
                Err(error) => return self.fail(error, cx),
            }
        }
        if let Some(path) = self.store.path(&self.current) {
            open_in_editor(&path, cx);
        }
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = selection.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| match this.store.import(&path) {
                Ok(id) => this.select(id, cx),
                Err(error) => this.fail(error, cx),
            });
        })
        .detach();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let source = match self.store.source(self.resolved(cx)) {
            Ok(source) => source,
            Err(error) => return self.fail(error, cx),
        };
        let name = format!("{}.toml", self.resolved(cx));
        let selection = cx.prompt_for_new_path(Path::new(""), Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = selection.await else {
                return;
            };
            if let Err(error) = write_atomically(&path, source.as_bytes()) {
                let _ = this.update(cx, |this, cx| this.fail(error, cx));
            }
        })
        .detach();
    }

    fn fail(&mut self, error: impl ToString, cx: &mut Context<Self>) {
        cx.emit(ThemesEvent::Failed(error.to_string().into()));
    }
}

/// Windows 默认没有关联 `.toml`，因此直接使用记事本。
fn open_in_editor(path: &Path, cx: &App) {
    if !cfg!(windows) || Command::new("notepad.exe").arg(path).spawn().is_err() {
        cx.open_with_system(path);
    }
}

pub fn menu_button(themes: &Entity<Themes>) -> impl IntoElement + use<> {
    let themes = themes.downgrade();
    Button::new("theme")
        .ghost()
        .size(px(28.))
        .icon(IconName::Palette)
        .tooltip("主题")
        .dropdown_menu(move |mut menu, _, cx| {
            let Some(entity) = themes.upgrade() else {
                return menu;
            };
            let state = entity.read(cx);
            let item = |label: SharedString, action: fn(&mut Themes, &mut Context<Themes>)| {
                let themes = themes.clone();
                PopupMenuItem::new(label).on_click(move |_, _, cx| {
                    let _ = themes.update(cx, action);
                })
            };
            let system = item("跟随系统（浅色 / 深色）".into(), |themes, cx| {
                themes.select(SYSTEM_THEME.into(), cx);
            });
            menu = menu
                .item(system.checked(state.current == SYSTEM_THEME))
                .separator();
            for entry in state.store.list() {
                let themes = themes.clone();
                let checked = entry.id == state.current;
                menu = menu.item(PopupMenuItem::new(entry.name).checked(checked).on_click(
                    move |_, _, cx| {
                        let id = entry.id.clone();
                        let _ = themes.update(cx, |themes, cx| themes.select(id, cx));
                    },
                ));
            }
            let edit = if state.store.path(&state.current).is_some() {
                "编辑主题文件"
            } else {
                "复制并编辑主题文件"
            };
            menu.separator()
                .item(item(edit.into(), Themes::edit))
                .item(item("导入主题…".into(), Themes::import))
                .item(item("导出当前主题…".into(), Themes::export))
        })
}

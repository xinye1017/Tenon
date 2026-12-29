mod commands;
mod state;
mod tray;

use std::path::PathBuf;

use state::SharedState;
use tauri::{Manager, WindowEvent};

fn startup_arg() -> Option<PathBuf> {
    std::env::args_os()
        .skip(1)
        .find(|arg| !arg.to_string_lossy().starts_with('-'))
        .map(PathBuf::from)
        .filter(|path| path.exists())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let shared = SharedState::new(startup_arg());

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(shared.clone())
        .setup(move |app| {
            let handle = app.handle().clone();
            let _ = tray::setup_tray(&handle);
            let hotkey_enabled = shared.0.lock().map(|g| g.settings.hotkey).unwrap_or(false);
            if hotkey_enabled {
                let _ = tray::apply_hotkey(&handle, true);
            }
            commands::theme::start_theme_watcher(handle, shared.clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main"
                && let WindowEvent::CloseRequested { api, .. } = event
            {
                let stay = window
                    .app_handle()
                    .state::<SharedState>()
                    .0
                    .lock()
                    .map(|g| g.settings.background)
                    .unwrap_or(false);
                if stay {
                    api.prevent_close();
                    let _ = window.hide();
                } else if let Ok(mut guard) = window.app_handle().state::<SharedState>().0.lock() {
                    // 确保退出时释放 AI 会话（触发 Windows Job Object 终止子进程树）。
                    guard.ai.session = None;
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            // Workspace & Shell
            commands::home::home_activity,
            commands::home::home_pending,
            commands::workspace::get_bootstrap,
            commands::workspace::open_workspace,
            commands::workspace::close_workspace,
            commands::workspace::list_tree,
            commands::workspace::expand_directory,
            commands::workspace::collapse_directory,
            commands::workspace::record_recent_file,
            commands::workspace::quick_open_scan,
            commands::workspace::quick_open_query,
            commands::workspace::update_settings,
            commands::workspace::check_recent_paths,
            commands::workspace::remove_recent_workspace,
            commands::workspace::remove_recent_file,
            commands::workspace::clear_recent_workspaces,
            commands::workspace::clear_recent_files,
            commands::workspace::reveal_path,
            commands::workspace::open_external_url,
            commands::workspace::open_folder_containing,
            commands::workspace::check_path_exists,
            // Document (strictly read-only reader, ADR 0012)
            commands::document::read_document,
            commands::document::read_local_image,
            commands::document::search_in_document,
            commands::document::resolve_link,
            commands::document::parse_interactive_block,
            commands::document::load_home_note,
            // Full-text search
            commands::search::search_vault,
            commands::search::search_recent,
            commands::search::search_context_for_ai,
            // Projects & multi-Agent progress sync
            commands::project::project_list,
            commands::project::project_init,
            commands::project::project_register,
            commands::project::project_remove,
            commands::project::project_status,
            commands::project::project_update,
            commands::project::project_set_milestone,
            // Themes
            commands::theme::list_themes,
            commands::theme::get_active_theme,
            commands::theme::select_theme,
            commands::theme::clear_theme_error,
            commands::theme::customize_theme,
            commands::theme::import_theme,
            commands::theme::export_theme,
            commands::theme::open_theme_file,
            // Capture & Inbox
            commands::capture::capture_list,
            commands::capture::capture_set_inbox,
            commands::capture::capture_submit_paths,
            commands::capture::capture_confirm_folder_import,
            commands::capture::capture_submit_text,
            commands::capture::capture_clipboard,
            commands::capture::capture_cancel,
            commands::capture::capture_retry,
            commands::capture::capture_clear_finished,
            commands::capture::capture_suggestions,
            commands::capture::capture_ai_review,
            commands::capture::capture_confirm_suggestion,
            commands::capture::capture_hide_quick_window,
            // AI Assistant
            commands::assistant::ai_list_providers,
            commands::assistant::ai_set_executable,
            commands::assistant::ai_get_state,
            commands::assistant::ai_preview_context,
            commands::assistant::ai_new_session,
            commands::assistant::ai_start_or_send,
            commands::assistant::ai_cancel,
            commands::assistant::ai_respond_approval,
            commands::assistant::ai_list_history,
            commands::assistant::ai_open_history,
            // Organize
            commands::organize::org_load,
            commands::organize::org_rescan,
            commands::organize::org_save_scope,
            commands::organize::org_remove_target,
            commands::organize::org_confirm,
            commands::organize::org_withdraw,
            commands::organize::org_forget_example,
            commands::organize::org_save_collection,
            commands::organize::org_delete_collection,
            commands::organize::org_preview_rules,
            commands::organize::org_enable_rules,
            commands::organize::org_rollback_rules,
            commands::organize::org_save_guidance,
            commands::organize::org_evaluate_metrics,
            commands::organize::org_build_plan,
            commands::organize::org_set_moves_enabled,
            commands::organize::org_move_single,
            commands::organize::org_undo_single,
            commands::organize::org_move_batch,
            commands::organize::org_cancel_batch,
            commands::organize::org_undo_batch,
            commands::organize::org_model_classify_preview,
            commands::organize::org_model_refine_preview,
            commands::organize::org_run_model_classify,
            commands::organize::org_export_data,
            commands::organize::org_clear_data,
            commands::organize::org_open_data_dir,
        ])
        .run(tauri::generate_context!())
        .expect("启动 Tenon Tauri 应用失败");
}

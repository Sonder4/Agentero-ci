//! Command registration shared between desktop and iOS.
//!
//! Desktop-only commands are listed once via `$($desktop:path),*` so the iOS
//! branch does not duplicate the common list.

/// Commands available on every platform (including iOS).
/// Desktop-only extras are appended by the caller; `$extra` stays a raw token
/// stream so individual entries can carry `#[cfg(...)]` (e.g. features that
/// need the desktop PDFium stack and are absent on mobile targets).
macro_rules! common_commands {
    ($($extra:tt)*) => {
        ::tauri::generate_handler![
            crate::features::system::settings::commands::settings_get,
            crate::features::system::settings::commands::settings_set,
            crate::features::system::settings::commands::settings_update_frontend_preferences,
            crate::features::system::settings::commands::network_system_proxy,
            crate::features::system::settings::commands::list_system_fonts,
            crate::features::system::settings::commands::easy_scholar_probe,
            crate::features::system::settings::commands::institution_proxy_probe,
            crate::features::system::settings::commands::institution_proxy_presets,
            crate::features::system::settings::commands::institution_proxy_login_open,
            crate::features::system::builtin::builtin_provider_status,
            crate::features::decision::commands::decision_gateway_decide,
            crate::features::paper::analyze::layout::model_assets::commands::layout_model_status,
            crate::features::paper::analyze::layout::hosted::commands::layout_remote_analyze_pdf,
            crate::features::paper::analyze::layout::hosted::commands::layout_remote_cancel,
            crate::features::paper::analyze::layout::hosted::commands::layout_remote_probe,
            crate::features::agent::commands::agent_list_agents,
            crate::features::agent::commands::agent_list_skills,
            crate::features::agent::commands::agent_scan_catalog,
            crate::features::agent::commands::agent_check_catalog_updates,
            crate::features::agent::commands::agent_upsert_agent,
            crate::features::agent::commands::agent_ensure_catalog,
            crate::features::agent::commands::agent_remove_agent,
            crate::features::agent::commands::agent_set_agent_enabled,
            crate::features::agent::commands::agent_set_default,
            crate::features::agent::commands::agent_set_user_agent,
            crate::features::agent::commands::agent_probe,
            crate::features::agent::commands::agent_probe_catalog,
            crate::features::agent::commands::doctor_check_host,
            crate::features::agent::commands::doctor_install_node,
            crate::features::agent::commands::doctor_check_agents,
            crate::features::system::network::commands::doctor_check_network,
            crate::features::system::desktop_apps::commands::desktop_apps_probe,
            crate::features::system::desktop_apps::commands::desktop_app_open,
            crate::features::agent::commands::agent_rebind_event_window,
            crate::features::agent::commands::agent_cancel_run,
            crate::features::agent::commands::agent_steer_run,
            crate::features::jobs::commands::job_parse_refs_enqueue,
            crate::features::jobs::commands::job_parse_body_enqueue,
            crate::features::jobs::commands::job_layout_analyze_enqueue,
            crate::features::jobs::commands::job_layout_translate_enqueue,
            crate::features::jobs::commands::job_layout_translate_claim,
            crate::features::jobs::commands::job_download_assets_enqueue,
            crate::features::jobs::commands::job_import_enqueue,
            crate::features::jobs::commands::job_connector_sync_enqueue,
            crate::features::jobs::commands::job_citing_scan_enqueue,
            crate::features::jobs::commands::job_library_io_enqueue,
            crate::features::jobs::commands::job_metadata_refresh_enqueue,
            crate::features::jobs::commands::job_model_download_enqueue,
            crate::features::jobs::commands::job_paper_assets_status,
            crate::features::jobs::commands::job_reconcile_paper,
            crate::features::jobs::commands::job_backfill_preview,
            crate::features::jobs::commands::job_backfill_enqueue,
            crate::features::paper::ingest::commands::paper_ingest_reconcile,
            crate::features::jobs::commands::job_papers_needing_assets,
            crate::features::jobs::commands::job_focus_paper,
            crate::features::jobs::commands::job_reorder,
            crate::features::jobs::commands::job_cancel,
            crate::features::jobs::commands::job_report,
            crate::features::jobs::commands::job_list,
            crate::features::jobs::commands::clear_parse_results,
            crate::features::jobs::commands::clear_and_reparse,
            crate::features::agent::commands::agent_respond_permission,
            crate::features::agent::commands::agent_respond_elicitation,
            crate::features::agent::commands::agent_respond_ask_user,
            crate::features::agent::commands::agent_resolve_citation,
            crate::features::markdown::wiki::commands::graph_get_backlinks,
            crate::features::markdown::wiki::commands::wiki_resolve,
            crate::features::markdown::wiki::commands::wiki_embed_read,
            crate::features::markdown::wiki::commands::wiki_search,
            crate::features::markdown::wiki::commands::wiki_rename_heading,
            crate::features::markdown::wiki::commands::graph_rebuild,
            crate::features::markdown::wiki::commands::graph_apply_paths,
            crate::features::vault::doctor::commands::doctor_check,
            crate::features::vault::doctor::commands::doctor_apply_aliases,
            crate::features::vault::doctor::commands::doctor_ignore_aliases,
            crate::features::vault::doctor::commands::doctor_set_dirty_paths,
            crate::features::vault::doctor::commands::doctor_plan_wikilinks,
            crate::features::vault::doctor::commands::doctor_apply_wikilinks,
            crate::features::vault::doctor::commands::doctor_apply_visual_marks,
            crate::features::vault::doctor::commands::doctor_fix_catalog_duplicates,
            crate::features::vault::commands::vault_create,
            crate::features::vault::commands::vault_ensure,
            crate::app::vault_session::fs_scope::vault_allow_fs_scope,
            crate::app::vault_session::lifecycle::vault_hold,
            crate::app::vault_session::lifecycle::vault_release,
            crate::features::vault::commands::vault_tree_build,
            crate::features::vault::commands::vault_tree_children,
            crate::features::vault::rename::commands::wiki_move,
            crate::features::vault::rename::commands::wiki_external_rename_preview,
            crate::features::vault::rename::commands::wiki_apply_external_rename_repair,
            crate::features::vault::trash::commands::path_trash,
            crate::features::vault::trash::commands::path_list_trash,
            crate::features::vault::trash::commands::path_restore_item,
            crate::features::vault::trash::commands::path_purge_item,
            crate::features::vault::trash::commands::path_purge_trash,
            crate::features::translate::commands::translate_text,
            crate::features::translate::commands::translate_text_stream,
            crate::features::translate::dictionary::dictionary_lookup,
            crate::features::translate::layout_cache::layout_translate_cache_write,
            crate::features::paper::import::commands::lookup_import_batch,
            crate::features::paper::import::commands::chat_import_extract,
            crate::features::paper::import::commands::skill_install,
            crate::features::paper::import::commands::skill_discard,
            crate::features::vault::managed_skills::managed_skills_list,
            crate::features::vault::managed_skills::managed_skills_conflicts,
            crate::features::vault::managed_skills::managed_skills_replace,
            crate::features::vault::managed_skills::managed_skills_change,
            crate::features::vault::managed_skills::managed_skills_sync,
            crate::features::paper::import::commands::paper_import_local_pdf,
            crate::features::paper::import::commands::paper_resolve_identifier,
            crate::features::paper::import::commands::paper_stage_import_file,
            crate::features::paper::import::commands::notes_template_seed,
            crate::features::paper::zotero::commands::paper_export,
            crate::features::paper::zotero::commands::paper_import,
            crate::features::paper::analyze::refs::commands::paper_refs_parse,
            crate::features::paper::analyze::refs::commands::paper_refs_list,
            crate::features::paper::analyze::refs::commands::library_citing_scan,
            crate::features::paper::discovery::coolpapers::commands::paper_coolpapers_notes,
            crate::features::paper::discovery::coolpapers::commands::paper_coolpapers_import,
                        crate::features::paper::catalog::commands::catalog_list_properties,
            crate::features::paper::catalog::commands::catalog_create_property,
            crate::features::paper::catalog::commands::catalog_update_property,
            crate::features::paper::catalog::commands::catalog_delete_property,
            crate::features::paper::catalog::commands::catalog_set_paper_property,
            crate::features::paper::catalog::commands::catalog_create_option_and_set,
            crate::features::paper::catalog::commands::catalog_delete_property_option,
            crate::features::paper::catalog::commands::paper_open_bundle,
            crate::features::paper::catalog::commands::paper_get,
            crate::features::paper::catalog::commands::paper_list,
            crate::features::paper::catalog::commands::paper_move,
            crate::features::paper::catalog::commands::paper_copy,
            crate::features::paper::catalog::commands::paper_repath,
            crate::features::paper::catalog::commands::paper_set_is_read,
            crate::features::paper::catalog::commands::paper_update_meta,
            crate::features::paper::catalog::commands::paper_set_tags,
            crate::features::paper::catalog::commands::paper_sync_publication,
            crate::features::paper::catalog::commands::paper_rescan,
            crate::features::paper::catalog::commands::paper_ensure_rows,
            crate::features::paper::catalog::commands::paper_page_counts,
            crate::features::paper::catalog::commands::paper_set_page_counts,
            crate::features::paper::catalog::commands::paper_reading_activity_batch,
            crate::features::markdown::search::commands::vault_search,
            crate::features::markdown::tables::commands::research_table_list,
            crate::features::markdown::tables::commands::research_table_backlinks,
            crate::core::usage::commands::activity_record_events,
            crate::core::usage::commands::usage_clear,
            crate::core::usage::commands::usage_board_query,
            crate::app::logging::logs_clear,
            crate::app::logging::export::diagnostics_preview,
            crate::app::logging::export::diagnostics_export,
            crate::features::paper::discovery::feeds::commands::feeds_list,
            crate::features::paper::discovery::feeds::commands::feeds_add,
            crate::features::paper::discovery::feeds::commands::feeds_remove,
            crate::features::paper::discovery::feeds::commands::feeds_rename,
            crate::features::paper::discovery::feeds::commands::feeds_refresh,
            crate::features::paper::discovery::feeds::commands::feeds_items,
            crate::features::paper::discovery::feeds::commands::feeds_set_read,
            crate::features::paper::discovery::feeds::commands::feeds_mark_imported,
            crate::features::paper::discovery::pwc::commands::paper_pwc_import,
            crate::features::paper::discovery::scratch::plaza_scratch_prepare,
            crate::features::paper::discovery::scratch::plaza_scratch_stats,
            crate::features::paper::discovery::scratch::plaza_scratch_clear,
            crate::features::paper::discovery::feeds::commands::feeds_set_pinned,
            crate::features::paper::discovery::feeds::commands::feeds_resolve_body,
            crate::features::paper::discovery::recommend::commands::recommend_arxiv,
            crate::features::paper::discovery::recommend::commands::recommend_arxiv_last,
            crate::features::paper::discovery::recommend::commands::probe_embedding,
            crate::features::paper::discovery::recommend::commands::configure_local_embedding,
            crate::features::paper::discovery::recommend::commands::paper_semantic,
            crate::app::menu::set_locale,
            crate::app::menu::set_menu_shortcut_recording,
            $($extra)*
        ]
    };
}

/// Attach the platform-appropriate invoke handler to the builder.
pub fn attach_handlers(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    #[cfg(not(target_os = "ios"))]
    {
        builder.invoke_handler(common_commands![
            #[cfg(target_os = "android")]
            crate::app::android_theme::set_android_window_theme,
            #[cfg(target_os = "android")]
            crate::app::android_theme::set_android_tablet_fullscreen,
            #[cfg(target_os = "android")]
            crate::app::android_theme::set_android_gesture_regions,
            #[cfg(target_os = "android")]
            crate::app::android_storage::android_storage_info,
            #[cfg(target_os = "android")]
            crate::app::android_storage::android_storage_request_permission,
            #[cfg(target_os = "android")]
            crate::app::android_storage::android_storage_open_settings,
            #[cfg(target_os = "android")]
            crate::app::android_storage::android_storage_ensure_shared_dir,
            #[cfg(target_os = "android")]
            crate::app::android_storage::android_storage_pick_tree,
            #[cfg(target_os = "android")]
            crate::app::android_storage::android_storage_import_tree,
            #[cfg(target_os = "android")]
            crate::app::android_storage::android_storage_copy_to_shared,
            #[cfg(target_os = "android")]
            crate::app::android_storage::android_storage_delete_private,
            #[cfg(target_os = "android")]
            crate::app::android_storage::android_storage_probe,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::plugin_editor_state,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::plugin_list,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::forge::github_auth_status,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::forge::github_auth_test,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::forge::github_auth_import_gh,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::forge::github_commands::github_list_repositories,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::forge::github_commands::github_create_issue,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_accounts,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_has_builtin_client,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_report_insufficient_scopes,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_connect,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_rename,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_set_mobile_access,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_disconnect,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_list,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_import,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_download,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_cache_file,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::google_drive::gdrive_create_sync_folder,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::online::plugin_online_status,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::online::plugin_online_configure,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::online::plugin_online_run,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::online::plugin_online_cancel,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::online::plugin_online_save,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::plugin_inspect,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::plugin_install,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::plugin_configure,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::plugin_remove,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::plugin_activate,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::plugin_dev_load,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::plugin_unload,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::plugins::plugin_run,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::bridge::commands::bridge_start,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::bridge::commands::bridge_stop,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::bridge::commands::bridge_status,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::bridge::commands::bridge_offer,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::bridge::commands::bridge_pair_respond,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::bridge::commands::bridge_devices,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::bridge::commands::bridge_revoke_device,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::integration::bridge::commands::system_host_name,
            #[cfg(target_os = "android")]
            crate::integration::bridge::client_commands::bridge_connect,
            #[cfg(target_os = "android")]
            crate::integration::bridge::client_commands::bridge_resume,
            #[cfg(target_os = "android")]
            crate::integration::bridge::client_commands::bridge_disconnect,
            #[cfg(target_os = "android")]
            crate::integration::bridge::client_commands::bridge_status,
            #[cfg(target_os = "android")]
            crate::integration::bridge::client_commands::bridge_rpc,
            crate::features::zhihu::commands::zhihu_probe,
            crate::features::zhihu::commands::zhihu_search,
            crate::features::zhihu::commands::zhihu_question_draft,
            crate::features::agent::commands::agent_run_tool_lifecycle,
            crate::features::agent::commands::agent_run_partial_uninstall,
            crate::features::agent::commands::agent_lifecycle_cancel,
            crate::features::agent::commands::agent_tool_uninstall_info,
            crate::features::agent::commands::agent_run_once,
            crate::features::agent::team::commands::agent_team_open,
            crate::features::agent::team::commands::agent_team_action,
            crate::features::agent::team::commands::agent_team_claim_reports,
            crate::features::agent::team::commands::agent_team_finish_reports,
            crate::features::writing::review::commands::writing_review_start,
            crate::features::writing::review::commands::writing_review_get,
            crate::features::writing::review::commands::writing_review_decide,
            crate::features::writing::review::commands::writing_review_apply,
            crate::features::writing::review::commands::writing_review_cancel,
            crate::features::agent::commands::agent_list_sessions,
            crate::features::agent::commands::agent_load_session,
            crate::features::agent::commands::agent_fork_session,
            crate::features::agent::commands::agent_delete_session,
            crate::features::agent::commands::agent_warm,
            crate::features::agent::commands::agent_pi_project_trust_status,
            crate::features::agent::commands::agent_pi_project_trust_grant,
            crate::features::agent::commands::agent_managed_pi_get,
            crate::features::agent::commands::agent_managed_pi_save,
            crate::features::agent::commands::doctor_open_agent_login_terminal,
            crate::features::agent::commands::doctor_open_agent_cli_terminal,
            crate::integration::remote::commands::remote_connect,
            crate::integration::remote::commands::remote_ssh_config_hosts,
            crate::integration::remote::commands::remote_disconnect,
            crate::integration::remote::commands::remote_vault_ensure,
            crate::integration::remote::commands::remote_list,
            crate::integration::remote::commands::remote_read_text,
            crate::integration::remote::commands::remote_write_text,
            crate::integration::remote::commands::remote_mkdir,
            crate::integration::remote::commands::remote_remove,
            crate::integration::remote::commands::remote_write_bytes,
            crate::integration::remote::commands::remote_paper_list,
            crate::integration::remote::commands::remote_paper_get,
            crate::integration::remote::commands::remote_paper_rescan,
            crate::integration::remote::commands::remote_paper_set_tags,
            crate::integration::remote::commands::remote_paper_set_is_read,
            crate::integration::remote::commands::remote_cache_file,
            crate::integration::remote::commands::remote_cache_clear,
            crate::features::agent::commands::remote_agent_scan,
            crate::features::agent::commands::remote_agent_probe,
            crate::features::agent::commands::remote_agent_open_install_terminal,
            crate::app::terminal::commands::path_open_in_terminal,
            crate::app::terminal::commands::terminal_apps_probe,
            crate::app::open_with::commands::path_open_with_apps,
            crate::app::open_with::commands::path_open_with,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::app::open_with::commands::path_open_default,
            crate::app::window::commands::window_new,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::app::window::commands::chatgpt_sidebar_open,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::app::window::commands::chatgpt_sidebar_attach_quote,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::app::window::chatgpt_cli::chatgpt_sidebar_snapshot,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::app::window::commands::chatgpt_sidebar_hide,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::app::window::commands::chatgpt_sidebar_close,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::app::window::commands::chatgpt_sidebar_suspend,
            crate::app::sidebar_browser::sidebar_browser_command,
            crate::app::sidebar_browser::sidebar_browser_snapshot,
            crate::app::sidebar_browser::cookie_commands::sidebar_browser_cookie_command,
            crate::app::sidebar_browser::annotation_commands::sidebar_browser_annotation_command,
            crate::app::window::commands::settings_window_open,
            crate::app::window::commands::feature_window_open,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::app::window::commands::agent_window_set_pinned,
            crate::app::window::commands::doc_window_open,
            crate::features::paper::zotero::commands::zotero_scan,
            crate::features::paper::zotero::commands::zotero_migrate,
            crate::features::paper::zotero::sync::commands::zotero_sync,
            crate::integration::sync::commands::sync_get_status,
            crate::integration::sync::commands::sync_configure,
            crate::integration::sync::commands::sync_disconnect,
            crate::integration::sync::commands::sync_now,
            crate::integration::sync::commands::sync_overwrite_preview,
            crate::integration::sync::commands::sync_overwrite,
            crate::integration::sync::commands::sync_acknowledge_skipped,
            crate::integration::sync::commands::sync_scope_sizes,
            crate::features::vault::watcher::commands::fs_watch_start,
            crate::features::vault::watcher::commands::fs_watch_stop,
            crate::integration::word::word_get_status,
            crate::integration::word::word_set_enabled,
            crate::integration::word::word_cancel,
            crate::integration::word::word_submit,
            crate::integration::connector::commands::connector_get_status,
            crate::integration::connector::commands::connector_set_enabled,
            crate::integration::connector::commands::connector_set_vault,
            crate::integration::connector::commands::connector_set_parent_dir,
            crate::integration::connector::commands::connector_set_port,
            crate::integration::mcp::commands::mcp_get_status,
            crate::integration::mcp::managed::managed_mcp_list,
            crate::integration::mcp::managed::managed_mcp_change,
            crate::integration::mcp::managed::managed_mcp_sync,
            crate::integration::mcp::commands::mcp_set_enabled,
            crate::integration::mcp::commands::mcp_set_port,
            crate::integration::mcp::commands::mcp_set_vault,
            crate::integration::mcp::commands::mcp_set_known_vaults,
            crate::integration::mcp::commands::mcp_set_parent_dir,
            crate::integration::mcp::commands::mcp_tunnel_status,
            crate::integration::mcp::commands::mcp_tunnel_start,
            crate::integration::mcp::commands::mcp_tunnel_stop,
            crate::app::open_request::commands::vault_open_take_pending,
            crate::app::open_request::commands::ui_request_take_pending,
            crate::app::open_request::commands::ui_action_complete,
            crate::app::open_request::commands::ui_action_take_pending,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::system::updater::app_update_check,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::system::updater::app_update_status,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::system::updater::app_update_install,
            crate::features::cli_install::commands::cli_install_status,
            crate::features::cli_install::commands::cli_install_command,
            crate::features::cli_install::commands::cli_uninstall_command,
            crate::app::finder_service::commands::finder_service_status,
            crate::app::finder_service::commands::finder_service_install,
            crate::app::finder_service::commands::finder_service_uninstall,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::core::telemetry::commands::feedback_submit,
            crate::features::pdf::export::commands::export_system_cjk_font,
            crate::features::pdf::bookmarks::pdf_save_bookmarks,
            crate::features::web::commands::web_proxy_allow_host,
            crate::features::web::commands::html_preview_grant,
            crate::features::compile::detect_latex_engines,
            crate::features::compile::clean_latex_aux_files,
            crate::features::compile::chktex_lint,
            crate::features::compile::root::resolve_latex_root,
            crate::features::compile::types::latex_build_artifacts,
            crate::features::compile::project::latex_project_inspect,
            crate::features::compile::tools::latex_synctex_forward,
            crate::features::compile::tools::latex_synctex_backward,
            crate::features::compile::tools::latex_clean,
            crate::features::writing::sync::writing_sync_project,
            crate::features::writing::sync::writing_git_log,
            crate::features::writing::sync::writing_git_diff,
            crate::features::writing::sync::writing_git_restore,
            // Real-time preview shells out to LuaLaTeX and is desktop-only
            // (see `features::rtex`'s cfg gate).
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::rtex::rtex_status,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::rtex::rtex_start,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::rtex::rtex_edit,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::rtex::rtex_set_document,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::rtex::rtex_request_layout,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::rtex::rtex_pause_background,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::rtex::rtex_stop,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::rtex::rtex_kpsewhich,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::rtex::rtex_read_tex_file,
            // Research Lab (pure SSH experiments) and the embedded terminal are
            // Host-side desktop features.
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_machines_list,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_machine_save,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_machine_remove,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_machine_probe,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_machine_exec,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_campaigns_list,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_campaign_get,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_campaign_create,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_campaign_update,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_campaign_delete,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_run_propose,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_run_start,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_run_list,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_run_metrics,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_run_logs,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_run_cancel,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_run_decide,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_metric_log,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::experiments::commands::lab_start_polling,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::terminal_session::terminal_spawn,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::terminal_session::terminal_read,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::terminal_session::terminal_write,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::terminal_session::terminal_resize,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::terminal_session::terminal_kill,
            crate::features::jobs::commands::job_latex_compile_enqueue,
            // jEV smart highlights need the desktop PDFium stack (see
            // `features::jev`), so they are absent on mobile targets.
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::jobs::commands::job_jev_smart_highlights_enqueue,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::jev::commands::jev_probe_health,
        ])
    }
    #[cfg(target_os = "ios")]
    {
        builder.invoke_handler(common_commands![
            crate::integration::bridge::client_commands::bridge_connect,
            crate::integration::bridge::client_commands::bridge_resume,
            crate::integration::bridge::client_commands::bridge_disconnect,
            crate::integration::bridge::client_commands::bridge_status,
            crate::integration::bridge::client_commands::bridge_rpc,
        ])
    }
}

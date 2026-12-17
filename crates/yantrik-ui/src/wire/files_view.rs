//! Project the same controller used by yos onto the native Files window.

use crate::App;
use slint::Model;
use yantrik_ipc_contracts::files_window::{self as wire, Action, View};

pub(super) fn snapshot(ui: &App, listing: u64, changed: bool, selected: Vec<usize>) -> View {
    View {
        listing,
        selected,
        notice: ui.get_file_notice().to_string(),
        notice_created: ui.get_file_notice_created().to_string(),
        notice_created_dir: ui.get_file_notice_created_dir(),
        operation_busy: ui.get_file_operation_busy(),
        operation_text: ui.get_file_operation_text().to_string(),
        operation_progress: ui.get_file_operation_progress(),
        can_undo: ui.get_file_can_undo(),
        open_with_apps: ui
            .get_file_open_with_apps()
            .iter()
            .map(|row| wire::OpenWithItem {
                name: row.name.to_string(),
                id: row.id.to_string(),
                is_default: row.is_default,
            })
            .collect(),
        browser_path: ui.get_file_browser_path().to_string(),
        browser_entries: changed.then(|| {
            ui.get_file_browser_entries()
                .iter()
                .map(|row| wire::FileEntry {
                    name: row.name.to_string(),
                    is_dir: row.is_dir,
                    size_text: row.size_text.to_string(),
                    modified_text: row.modified_text.to_string(),
                    icon_char: row.icon_char.to_string(),
                    selected: row.selected,
                    item_count: row.item_count,
                    count_known: row.count_known,
                    count_reason: row.count_reason.to_string(),
                    changed_text: row.changed_text.to_string(),
                })
                .collect()
        }),
        browser_loading: ui.get_file_browser_loading(),
        breadcrumbs: ui
            .get_file_breadcrumbs()
            .iter()
            .map(|row| wire::BreadcrumbSegment {
                label: row.label.to_string(),
                full_path: row.full_path.to_string(),
            })
            .collect(),
        has_clipboard: ui.get_file_has_clipboard(),
        show_hidden: ui.get_file_show_hidden(),
        grid_view: ui.get_file_grid_view(),
        places: ui
            .get_file_places()
            .iter()
            .map(|row| wire::FilePlaceData {
                id: row.id.to_string(),
                label: row.label.to_string(),
                path: row.path.to_string(),
            })
            .collect(),
        recent: ui
            .get_file_recent()
            .iter()
            .map(|row| wire::FileRecentData {
                name: row.name.to_string(),
                size_text: row.size_text.to_string(),
                changed_text: row.changed_text.to_string(),
                icon_char: row.icon_char.to_string(),
            })
            .collect(),
        detail_data: {
            let row = ui.get_file_detail_data();
            wire::FileDetailData {
                name: row.name.to_string(),
                file_type: row.file_type.to_string(),
                size_text: row.size_text.to_string(),
                modified_text: row.modified_text.to_string(),
                path_text: row.path_text.to_string(),
                permissions: row.permissions.to_string(),
                preview_text: row.preview_text.to_string(),
                is_text_file: row.is_text_file,
                icon_char: row.icon_char.to_string(),
            }
        },
        free_space_text: ui.get_file_free_space_text().to_string(),
        can_go_back: ui.get_file_can_go_back(),
        can_go_forward: ui.get_file_can_go_forward(),
        ai_summary: ui.get_file_ai_summary().to_string(),
        is_summarizing: ui.get_file_is_summarizing(),
        dir_type_badge: ui.get_file_dir_type_badge().to_string(),
        selection_count: ui.get_file_selection_count(),
        selection_size_text: ui.get_file_selection_size_text().to_string(),
        detail_panel_visible: ui.get_file_detail_panel_visible(),
        selected_index: ui.get_file_selected_index(),
        tabs: ui
            .get_file_tabs()
            .iter()
            .map(|row| wire::FileTabData {
                path: row.path.to_string(),
                label: row.label.to_string(),
                is_active: row.is_active,
            })
            .collect(),
        active_tab: ui.get_file_active_tab(),
        quick_look_open: ui.get_file_quick_look_open(),
        quick_look_content: ui.get_file_quick_look_content().to_string(),
        quick_look_name: ui.get_file_quick_look_name().to_string(),
        trash_mode: ui.get_file_trash_mode(),
        trash_count: ui.get_file_trash_count(),
    }
}

pub(super) fn apply(ui: &App, action: Action) {
    match action {
        Action::Displayed => (),
        Action::Grid(grid) => ui.set_file_grid_view(grid),
        Action::Details(visible) => ui.set_file_detail_panel_visible(visible),
        Action::Refresh => ui.invoke_file_refresh(),
        Action::CancelOperation => ui.invoke_file_cancel_operation(),
        Action::UndoTrash => ui.invoke_file_undo_trash(),
        Action::OpenWith(a) => ui.invoke_file_open_with(a.into()),
        Action::OpenWithAlways(a, b) => ui.invoke_file_open_with_always(a.into(), b.into()),
        Action::OpenWithRequested => ui.invoke_file_open_with_requested(),
        Action::DismissNotice => ui.invoke_file_dismiss_notice(),
        Action::NavigateDir(a) => ui.invoke_file_navigate_dir(a.into()),
        Action::Open(a) => ui.invoke_file_open(a.into()),
        Action::GoUp => ui.invoke_file_go_up(),
        Action::NavigateToPath(a) => ui.invoke_file_navigate_to_path(a.into()),
        Action::ToggleHidden => ui.invoke_file_toggle_hidden(),
        Action::Delete(a) => ui.invoke_file_delete(a.into()),
        Action::Rename(a, b) => ui.invoke_file_rename(a.into(), b.into()),
        Action::Copy(a) => ui.invoke_file_copy(a.into()),
        Action::Cut(a) => ui.invoke_file_cut(a.into()),
        Action::Paste => ui.invoke_file_paste(),
        Action::CreateFolder(a) => ui.invoke_file_create_folder(a.into()),
        Action::SelectionChanged(a) => ui.invoke_file_selection_changed(a.into()),
        Action::GoBack => ui.invoke_file_go_back(),
        Action::GoForward => ui.invoke_file_go_forward(),
        Action::SortChanged(a, b) => ui.invoke_file_sort_changed(a.into(), b),
        Action::FilterChanged(a) => ui.invoke_file_filter_changed(a.into()),
        Action::RequestSummarize => ui.invoke_file_request_summarize(),
        Action::RequestAskAi => ui.invoke_file_request_ask_ai(),
        Action::CreateFile(a) => ui.invoke_file_create_file(a.into()),
        Action::MultiSelectClicked(a, b, c) => ui.invoke_file_multi_select_clicked(a, b, c),
        Action::SelectAll => ui.invoke_file_select_all(),
        Action::ClearSelection => ui.invoke_file_clear_selection(),
        Action::DeleteSelected => ui.invoke_file_delete_selected(),
        Action::CopySelected => ui.invoke_file_copy_selected(),
        Action::CutSelected => ui.invoke_file_cut_selected(),
        Action::ContextCopyPath(a) => ui.invoke_file_context_copy_path(a.into()),
        Action::SendToDesktop(a) => ui.invoke_file_send_to_desktop(a.into()),
        Action::ContextOpenTerminal => ui.invoke_file_context_open_terminal(),
        Action::ContextCompress(a) => ui.invoke_file_context_compress(a.into()),
        Action::NewTab => ui.invoke_file_new_tab(),
        Action::CloseTab(a) => ui.invoke_file_close_tab(a),
        Action::SwitchTab(a) => ui.invoke_file_switch_tab(a),
        Action::QuickLook(a) => ui.invoke_file_quick_look(a),
        Action::CloseQuickLook => ui.invoke_file_close_quick_look(),
        Action::ToggleTrash => ui.invoke_file_toggle_trash(),
        Action::EmptyTrash => ui.invoke_file_empty_trash(),
        Action::RestoreFromTrash(a) => ui.invoke_file_restore_from_trash(a),
    }
}

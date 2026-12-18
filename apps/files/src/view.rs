use crate::FilesApp;
use slint::Model;
use std::collections::BTreeSet;
use yantrik_ipc_contracts::files_window::{Action, View};

#[derive(Default)]
pub(crate) struct Rows {
    entries: std::rc::Rc<slint::VecModel<crate::FileEntry>>,
    selected: BTreeSet<usize>,
}

impl Rows {
    pub fn show(&mut self, ui: &FilesApp, v: View) {
        let selected: BTreeSet<_> = v.selected.into_iter().collect();
        if let Some(entries) = v.browser_entries {
            self.entries.set_vec(
                entries
                    .into_iter()
                    .map(|row| crate::FileEntry {
                        name: row.name.into(),
                        is_dir: row.is_dir,
                        size_text: row.size_text.into(),
                        modified_text: row.modified_text.into(),
                        icon_char: row.icon_char.into(),
                        selected: row.selected,
                        item_count: row.item_count,
                        count_known: row.count_known,
                        count_reason: row.count_reason.into(),
                        changed_text: row.changed_text.into(),
                    })
                    .collect::<Vec<_>>(),
            );
            ui.set_file_browser_entries(slint::ModelRc::from(self.entries.clone()));
        } else {
            for &i in self.selected.symmetric_difference(&selected) {
                if let Some(mut row) = self.entries.row_data(i) {
                    row.selected = selected.contains(&i);
                    self.entries.set_row_data(i, row);
                }
            }
        }
        self.selected = selected;
        ui.set_file_notice(v.notice.into());
        ui.set_file_notice_created(v.notice_created.into());
        ui.set_file_notice_created_dir(v.notice_created_dir);
        ui.set_file_operation_busy(v.operation_busy);
        ui.set_file_operation_text(v.operation_text.into());
        ui.set_file_operation_progress(v.operation_progress);
        ui.set_file_can_undo(v.can_undo);
        ui.set_file_open_with_apps(slint::ModelRc::new(slint::VecModel::from(
            v.open_with_apps
                .into_iter()
                .map(|row| crate::OpenWithItem {
                    name: row.name.into(),
                    id: row.id.into(),
                    is_default: row.is_default,
                })
                .collect::<Vec<_>>(),
        )));
        ui.set_file_browser_path(v.browser_path.into());
        ui.set_file_browser_loading(v.browser_loading);
        ui.set_file_breadcrumbs(slint::ModelRc::new(slint::VecModel::from(
            v.breadcrumbs
                .into_iter()
                .map(|row| crate::BreadcrumbSegment {
                    label: row.label.into(),
                    full_path: row.full_path.into(),
                })
                .collect::<Vec<_>>(),
        )));
        ui.set_file_has_clipboard(v.has_clipboard);
        ui.set_file_show_hidden(v.show_hidden);
        ui.set_file_grid_view(v.grid_view);
        ui.set_file_places(slint::ModelRc::new(slint::VecModel::from(
            v.places
                .into_iter()
                .map(|row| crate::FilePlaceData {
                    id: row.id.into(),
                    label: row.label.into(),
                    path: row.path.into(),
                })
                .collect::<Vec<_>>(),
        )));
        ui.set_file_recent(slint::ModelRc::new(slint::VecModel::from(
            v.recent
                .into_iter()
                .map(|row| crate::FileRecentData {
                    name: row.name.into(),
                    size_text: row.size_text.into(),
                    changed_text: row.changed_text.into(),
                    icon_char: row.icon_char.into(),
                })
                .collect::<Vec<_>>(),
        )));
        ui.set_file_detail_data({
            let row = v.detail_data;
            crate::FileDetailData {
                name: row.name.into(),
                file_type: row.file_type.into(),
                size_text: row.size_text.into(),
                modified_text: row.modified_text.into(),
                path_text: row.path_text.into(),
                permissions: row.permissions.into(),
                preview_text: row.preview_text.into(),
                is_text_file: row.is_text_file,
                icon_char: row.icon_char.into(),
            }
        });
        ui.set_file_free_space_text(v.free_space_text.into());
        ui.set_file_can_go_back(v.can_go_back);
        ui.set_file_can_go_forward(v.can_go_forward);
        ui.set_file_ai_summary(v.ai_summary.into());
        ui.set_file_is_summarizing(v.is_summarizing);
        ui.set_file_dir_type_badge(v.dir_type_badge.into());
        ui.set_file_selection_count(v.selection_count);
        ui.set_file_selection_size_text(v.selection_size_text.into());
        ui.set_file_detail_panel_visible(v.detail_panel_visible);
        ui.set_file_selected_index(v.selected_index);
        ui.set_file_tabs(slint::ModelRc::new(slint::VecModel::from(
            v.tabs
                .into_iter()
                .map(|row| crate::FileTabData {
                    path: row.path.into(),
                    label: row.label.into(),
                    is_active: row.is_active,
                })
                .collect::<Vec<_>>(),
        )));
        ui.set_file_active_tab(v.active_tab);
        ui.set_file_quick_look_open(v.quick_look_open);
        ui.set_file_quick_look_content(v.quick_look_content.into());
        ui.set_file_quick_look_name(v.quick_look_name.into());
        ui.set_file_trash_mode(v.trash_mode);
        ui.set_file_trash_count(v.trash_count);
    }
}

pub(crate) fn wire(ui: &FilesApp, send: impl Fn(Action) + Clone + 'static) {
    macro_rules! bind {
        ($callback:ident, || $action:expr) => {{
            let send = send.clone();
            ui.$callback(move || send($action));
        }};
        ($callback:ident, |$($arg:ident),*| $action:expr) => {{
            let send = send.clone();
            ui.$callback(move |$($arg),*| send($action));
        }};
    }
    bind!(on_grid_changed, |grid| Action::Grid(grid));
    bind!(on_details_changed, |visible| Action::Details(visible));
    bind!(on_file_refresh, || Action::Refresh);
    bind!(on_file_cancel_operation, || Action::CancelOperation);
    bind!(on_file_undo_trash, || Action::UndoTrash);
    bind!(on_file_open_with, |a| Action::OpenWith(a.to_string()));
    bind!(on_file_open_with_always, |a, b| Action::OpenWithAlways(
        a.to_string(),
        b.to_string()
    ));
    bind!(on_file_open_with_requested, || Action::OpenWithRequested);
    bind!(on_file_dismiss_notice, || Action::DismissNotice);
    bind!(on_file_navigate_dir, |a| Action::NavigateDir(a.to_string()));
    bind!(on_file_open, |a| Action::Open(a.to_string()));
    bind!(on_file_go_up, || Action::GoUp);
    bind!(on_file_navigate_to_path, |a| Action::NavigateToPath(
        a.to_string()
    ));
    bind!(on_file_toggle_hidden, || Action::ToggleHidden);
    bind!(on_file_delete, |a| Action::Delete(a.to_string()));
    bind!(on_file_rename, |a, b| Action::Rename(
        a.to_string(),
        b.to_string()
    ));
    bind!(on_file_copy, |a| Action::Copy(a.to_string()));
    bind!(on_file_cut, |a| Action::Cut(a.to_string()));
    bind!(on_file_paste, || Action::Paste);
    bind!(on_file_create_folder, |a| Action::CreateFolder(
        a.to_string()
    ));
    bind!(on_file_selection_changed, |a| Action::SelectionChanged(
        a.to_string()
    ));
    bind!(on_file_go_back, || Action::GoBack);
    bind!(on_file_go_forward, || Action::GoForward);
    bind!(on_file_sort_changed, |a, b| Action::SortChanged(
        a.to_string(),
        b
    ));
    bind!(on_file_filter_changed, |a| Action::FilterChanged(
        a.to_string()
    ));
    bind!(on_file_request_summarize, || Action::RequestSummarize);
    bind!(on_file_request_ask_ai, || Action::RequestAskAi);
    bind!(on_file_create_file, |a| Action::CreateFile(a.to_string()));
    bind!(on_file_multi_select_clicked, |a, b, c| {
        Action::MultiSelectClicked(a, b, c)
    });
    bind!(on_file_select_all, || Action::SelectAll);
    bind!(on_file_clear_selection, || Action::ClearSelection);
    bind!(on_file_delete_selected, || Action::DeleteSelected);
    bind!(on_file_copy_selected, || Action::CopySelected);
    bind!(on_file_cut_selected, || Action::CutSelected);
    bind!(on_file_context_copy_path, |a| Action::ContextCopyPath(
        a.to_string()
    ));
    bind!(on_file_send_to_desktop, |a| Action::SendToDesktop(
        a.to_string()
    ));
    bind!(on_file_context_open_terminal, || {
        Action::ContextOpenTerminal
    });
    bind!(on_file_context_compress, |a| Action::ContextCompress(
        a.to_string()
    ));
    bind!(on_file_new_tab, || Action::NewTab);
    bind!(on_file_close_tab, |a| Action::CloseTab(a));
    bind!(on_file_switch_tab, |a| Action::SwitchTab(a));
    bind!(on_file_quick_look, |a| Action::QuickLook(a));
    bind!(on_file_close_quick_look, || Action::CloseQuickLook);
    bind!(on_file_toggle_trash, || Action::ToggleTrash);
    bind!(on_file_empty_trash, || Action::EmptyTrash);
    bind!(on_file_restore_from_trash, |a| Action::RestoreFromTrash(a));
}

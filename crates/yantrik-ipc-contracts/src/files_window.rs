//! Private messages on the inherited socket between the desktop Files controller and
//! its window. No named listener, action dispatch by string or caller tokens. The public
//! Files surface stays on the shell, including its separate per-Mind cursors.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub size_text: String,
    pub modified_text: String,
    pub icon_char: String,
    pub selected: bool,
    pub item_count: i32,
    pub count_known: bool,
    pub count_reason: String,
    pub changed_text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FilePlaceData {
    pub id: String,
    pub label: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FileRecentData {
    pub name: String,
    pub size_text: String,
    pub changed_text: String,
    pub icon_char: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OpenWithItem {
    pub name: String,
    pub id: String,
    pub is_default: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BreadcrumbSegment {
    pub label: String,
    pub full_path: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FileDetailData {
    pub name: String,
    pub file_type: String,
    pub size_text: String,
    pub modified_text: String,
    pub path_text: String,
    pub permissions: String,
    pub preview_text: String,
    pub is_text_file: bool,
    pub icon_char: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FileTabData {
    pub path: String,
    pub label: String,
    pub is_active: bool,
}

/// At most one unacknowledged view. Only a changed listing carries rows. Selection
/// changes use indices within that listing, so arrows and previews keep scroll position.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct View {
    pub listing: u64,
    pub selected: Vec<usize>,
    pub notice: String,
    pub notice_created: String,
    pub notice_created_dir: bool,
    pub operation_busy: bool,
    pub operation_text: String,
    pub operation_progress: f32,
    pub can_undo: bool,
    pub open_with_apps: Vec<OpenWithItem>,
    pub browser_path: String,
    pub browser_entries: Option<Vec<FileEntry>>,
    pub browser_loading: bool,
    pub breadcrumbs: Vec<BreadcrumbSegment>,
    pub has_clipboard: bool,
    pub show_hidden: bool,
    pub grid_view: bool,
    pub places: Vec<FilePlaceData>,
    pub recent: Vec<FileRecentData>,
    pub detail_data: FileDetailData,
    pub free_space_text: String,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub ai_summary: String,
    pub is_summarizing: bool,
    pub dir_type_badge: String,
    pub selection_count: i32,
    pub selection_size_text: String,
    pub detail_panel_visible: bool,
    pub selected_index: i32,
    pub tabs: Vec<FileTabData>,
    pub active_tab: i32,
    pub quick_look_open: bool,
    pub quick_look_content: String,
    pub quick_look_name: String,
    pub trash_mode: bool,
    pub trash_count: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Input {
    pub listing: u64,
    pub action: Action,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Action {
    Displayed,
    Grid(bool),
    Details(bool),
    Refresh,
    CancelOperation,
    UndoTrash,
    OpenWith(String),
    OpenWithAlways(String, String),
    OpenWithRequested,
    DismissNotice,
    NavigateDir(String),
    Open(String),
    GoUp,
    NavigateToPath(String),
    ToggleHidden,
    Delete(String),
    Rename(String, String),
    Copy(String),
    Cut(String),
    Paste,
    CreateFolder(String),
    SelectionChanged(String),
    GoBack,
    GoForward,
    SortChanged(String, bool),
    FilterChanged(String),
    RequestSummarize,
    RequestAskAi,
    CreateFile(String),
    MultiSelectClicked(i32, bool, bool),
    SelectAll,
    ClearSelection,
    DeleteSelected,
    CopySelected,
    CutSelected,
    ContextCopyPath(String),
    SendToDesktop(String),
    ContextOpenTerminal,
    ContextCompress(String),
    NewTab,
    CloseTab(i32),
    SwitchTab(i32),
    QuickLook(i32),
    CloseQuickLook,
    ToggleTrash,
    EmptyTrash,
    RestoreFromTrash(i32),
}

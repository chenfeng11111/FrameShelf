use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::ImportMode;
use frameshelf_core::rules::folder_tree::FolderNode;
use rune::TextEdit;
use std::collections::HashSet;

use super::UpdateDialogState;
use super::browse_state::FolderKey;

// ── Dialog state ────────────────────────────────────────────────────────────

pub struct NewLibraryDialogState {
    pub folder_path: String,
    pub folder_edit: TextEdit,
    pub name_edit: TextEdit,
    pub error_text: Option<String>,
    pub last_suggested_name: String,
}

pub struct ImportDialogState {
    pub sources: Vec<String>,
    pub selected_source: Option<usize>,
    pub target_folder: Option<String>,
    pub candidate_count: usize,
    pub candidate_size: i64,
    pub candidate_text: String,
    pub is_enumerating: bool,
    pub mode: ImportMode,
    pub ran_mode: Option<ImportMode>,
    pub is_running: bool,
    pub summary_text: String,
    pub progress_text: String,
    pub progress_value: f64,
    pub current_file_text: String,
    pub has_errors: bool,
    pub errors: Vec<String>,
    pub was_started: bool,
    pub cancel: Option<CancelToken>,
}

impl ImportDialogState {
    pub fn new(sources: Vec<String>, target_folder: Option<String>) -> Self {
        Self {
            sources,
            selected_source: None,
            target_folder,
            candidate_count: 0,
            candidate_size: 0,
            candidate_text: "正在统计…".to_string(),
            is_enumerating: false,
            mode: ImportMode::Copy,
            ran_mode: None,
            is_running: false,
            summary_text: String::new(),
            progress_text: String::new(),
            progress_value: 0.0,
            current_file_text: String::new(),
            has_errors: false,
            errors: Vec::new(),
            was_started: false,
            cancel: None,
        }
    }

    pub fn display_mode(&self) -> ImportMode {
        self.ran_mode.unwrap_or(self.mode)
    }

    pub fn mode_verb(mode: ImportMode) -> &'static str {
        match mode {
            ImportMode::Copy => "复制",
            ImportMode::Move => "剪切",
            ImportMode::Reference => "登记引用",
        }
    }

    /// Legacy `ModeBanner`: explains what the currently selected mode will do.
    pub fn mode_banner(&self) -> &'static str {
        match self.mode {
            ImportMode::Move => "本次导入：剪切到资源库，原文件会从原位置移走，无法撤销。",
            ImportMode::Reference => "本次导入：仅登记外部引用，文件保留在原位置。",
            ImportMode::Copy => "本次导入：复制到资源库，原文件保留在原位置。",
        }
    }

    /// Legacy `TargetSummary`: target folder description for the selected mode.
    pub fn target_summary(&self) -> String {
        if self.mode == ImportMode::Reference {
            return "文件保留在原位置，仅登记引用。".to_string();
        }
        let target = match self.target_folder.as_deref().filter(|f| !f.is_empty()) {
            Some(folder) => format!("资源库根目录\\{folder}"),
            None => "资源库根目录".to_string(),
        };
        if self.mode == ImportMode::Move {
            format!("目标文件夹：{target}。原文件会从原位置移走。")
        } else {
            format!("目标文件夹：{target}")
        }
    }

    pub fn progress_percent(&self) -> f64 {
        self.progress_value.clamp(0.0, 100.0)
    }
}

pub struct MoveToDialogState {
    pub roots: Vec<FolderNode>,
    pub expanded: HashSet<FolderKey>,
    pub selected: Option<FolderKey>,
    pub media_ids: Vec<i64>,
    pub error_text: Option<String>,
    /// Set when the dialog opens; the poll hook scrolls the initial source
    /// folder row into view once.
    pub scroll_pending: bool,
}

pub struct TagPickerDialogState {
    pub media_ids: Vec<i64>,
    pub search_edit: TextEdit,
    pub show_assigned: bool,
    pub collapsed_sections: HashSet<i64>,
    pub checked_new: HashSet<i64>,
    pub error_text: Option<String>,
}

pub enum TextPromptPurpose {
    NewFolder { parent: Option<String> },
    RenameFolder { folder: String },
    RenameMedia { media_ids: Vec<i64> },
    RenameTag { tag_id: i64 },
    NewTagGroup,
    RenameTagGroup { group_id: i64 },
    AddMarker { media_id: i64, position_ms: i64 },
    EditMarker { marker_id: i64, media_id: i64 },
}

pub struct TextPromptDialogState {
    pub title: String,
    pub label: String,
    pub edit: TextEdit,
    pub error_text: Option<String>,
    pub purpose: TextPromptPurpose,
}

pub struct RatingNoteDialogState {
    pub edit: TextEdit,
}

pub enum MessageAction {
    None,
    DeleteFolder {
        folder: String,
        count: usize,
    },
    RemoveMedia {
        ids: Vec<i64>,
    },
    ConfirmCutImport,
    DeleteTag {
        tag_id: i64,
        name: String,
        count: i32,
    },
    DeleteTagGroup {
        group_id: i64,
        name: String,
    },
    /// 用户确认丢弃损坏的资源库数据并重建。
    RecreateCorruptLibrary {
        root_path: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    Confirm,
    Error,
    Info,
}

/// 普通消息弹窗上的附加操作按钮。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageExtraAction {
    CheckUpdate,
}

pub struct MessageState {
    pub kind: MessageKind,
    pub title: String,
    pub message: String,
    pub confirm_label: String,
    pub action: MessageAction,
    pub extra_action: Option<MessageExtraAction>,
}

#[allow(clippy::large_enum_variant)]
pub enum DialogState {
    NewLibrary(NewLibraryDialogState),
    Import(ImportDialogState),
    MoveTo(MoveToDialogState),
    TagPicker(TagPickerDialogState),
    TextPrompt(TextPromptDialogState),
    RatingNote(RatingNoteDialogState),
    Update(UpdateDialogState),
}

impl DialogState {
    pub fn key(&self) -> &'static str {
        match self {
            Self::NewLibrary(_) => "dialog-new-library",
            Self::Import(_) => "dialog-import",
            Self::MoveTo(_) => "dialog-move-to",
            Self::TagPicker(_) => "dialog-tag-picker",
            Self::TextPrompt(_) => "dialog-text-prompt",
            Self::RatingNote(_) => "dialog-rating-note",
            Self::Update(_) => "dialog-update",
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::NewLibrary(_) => "新建资源库",
            Self::Import(_) => "导入媒体",
            Self::MoveTo(_) => "移动到",
            Self::TagPicker(_) => "添加标签",
            Self::TextPrompt(state) => &state.title,
            Self::RatingNote(_) => "评分备注",
            Self::Update(_) => "检查更新",
        }
    }

    pub fn allows_close(&self) -> bool {
        match self {
            Self::Import(state) => !state.is_running,
            Self::Update(state) => state.allows_close(),
            _ => true,
        }
    }
}

use macroquad::prelude::*;

pub mod map;
pub mod sfx;
pub mod sprite;
pub mod text;
pub mod wave;

pub use map::MapEditor;
pub use sfx::SfxEditor;
pub use sprite::SpriteEditor;
pub use text::{operations, Cursor, CursorPosition, History, Selection, TextBuffer};
pub use wave::WaveEditor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorCommand {
    None,
    ExitToTerminal,
    Save,
    Run,
    PreviewWave(u8),
    PreviewSfx { song: u8, frame: u16, toggle: bool },
    Stop,
}

pub struct EditorOutput {
    pub action: EditorCommand,
    pub modified: bool,
}

impl EditorOutput {
    pub fn none() -> Self {
        Self {
            action: EditorCommand::None,
            modified: false,
        }
    }

    pub fn action(action: EditorCommand) -> Self {
        Self {
            action,
            modified: false,
        }
    }

    pub fn modified() -> Self {
        Self {
            action: EditorCommand::None,
            modified: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommonEditorAction {
    ExitToTerminal,
    Save,
    Run,
    Undo,
    Redo,
}

pub fn common_editor_action(modifier: bool, shift: bool) -> Option<CommonEditorAction> {
    if is_key_pressed(KeyCode::Escape) {
        return Some(CommonEditorAction::ExitToTerminal);
    }
    if modifier && !shift && is_key_pressed(KeyCode::S) {
        return Some(CommonEditorAction::Save);
    }
    if modifier && !shift && (is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter)) {
        return Some(CommonEditorAction::Run);
    }
    if modifier && !shift && is_key_pressed(KeyCode::Z) {
        return Some(CommonEditorAction::Undo);
    }
    if (modifier && is_key_pressed(KeyCode::Y)) || (modifier && shift && is_key_pressed(KeyCode::Z))
    {
        return Some(CommonEditorAction::Redo);
    }
    None
}

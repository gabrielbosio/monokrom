use macroquad::prelude::*;

use crate::config::{
    COLOR_BLACK, COLOR_DARK_GRAY, COLOR_WHITE, SCREEN_HEIGHT, SCREEN_WIDTH, TILE_HEIGHT, TILE_WIDTH,
};
use crate::editor::{operations, Cursor, CursorPosition, History, Selection, TextBuffer};
use crate::input::{get_dialog_action, EditorAction};
use crate::render::DrawHelpers;

/// Dialog for prompting user input (filename)
pub struct InputDialog {
    pub title: String,
    pub visible: bool,
    buffer: TextBuffer,
    cursor: Cursor,
    selection: Selection,
    history: History,
}

impl Default for InputDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl InputDialog {
    pub fn new() -> Self {
        Self {
            title: String::new(),
            visible: false,
            buffer: TextBuffer::new(),
            cursor: Cursor::new(),
            selection: Selection::new(),
            history: History::new(),
        }
    }

    pub fn show(&mut self, title: &str) {
        self.show_with_text(title, "");
    }

    pub fn show_with_text(&mut self, title: &str, initial: &str) {
        self.show_with_text_selected(title, initial);
        self.selection.clear();
    }

    /// Show the dialog with the initial text fully selected.
    pub fn show_with_text_selected(&mut self, title: &str, initial: &str) {
        self.title = title.to_string();
        let initial = initial.replace(['\r', '\n'], " ");
        self.buffer = TextBuffer::from_str(&initial);
        self.history.clear();
        let col = initial.chars().count();
        self.cursor.set_position(0, col);
        self.selection.clear_and_sync(self.cursor.position);
        if col > 0 {
            self.selection.start(CursorPosition::new(0, 0));
            self.selection.cursor = self.cursor.position;
        }
        self.visible = true;
    }

    pub fn hide(&mut self) {
        self.visible = false;
    }

    /// Current text in the input field.
    pub fn text(&self) -> String {
        self.buffer.to_string()
    }

    /// Process input and return result: Some(input) on confirm, None on cancel
    pub fn update(
        &mut self,
        clipboard: &mut operations::Clipboard,
        paste_cache: &mut Option<String>,
    ) -> Option<DialogResult> {
        if !self.visible {
            return None;
        }

        let action = get_dialog_action()?;
        #[cfg(not(target_arch = "wasm32"))]
        if action == EditorAction::Paste {
            if let Some(text) = operations::read_system_clipboard() {
                *paste_cache = Some(text);
            }
        }
        self.apply_action(action, clipboard, paste_cache)
    }

    fn apply_action(
        &mut self,
        action: EditorAction,
        clipboard: &mut operations::Clipboard,
        paste_cache: &mut Option<String>,
    ) -> Option<DialogResult> {
        match action {
            EditorAction::DialogConfirm => {
                let result = self.text();
                self.hide();
                return Some(DialogResult::Confirm(result));
            }
            EditorAction::DialogCancel => {
                self.hide();
                return Some(DialogResult::Cancel);
            }
            EditorAction::InsertChar(c) => operations::insert_char(
                &mut self.buffer,
                &mut self.cursor,
                &mut self.selection,
                &mut self.history,
                c,
            ),
            EditorAction::Backspace => operations::delete_before(
                &mut self.buffer,
                &mut self.cursor,
                &mut self.selection,
                &mut self.history,
            ),
            EditorAction::BackspaceWord => operations::delete_word_before(
                &mut self.buffer,
                &mut self.cursor,
                &mut self.selection,
                &mut self.history,
            ),
            EditorAction::Delete => operations::delete_at(
                &mut self.buffer,
                &mut self.cursor,
                &mut self.selection,
                &mut self.history,
            ),
            EditorAction::DeleteWord => operations::delete_word_after(
                &mut self.buffer,
                &mut self.cursor,
                &mut self.selection,
                &mut self.history,
            ),
            EditorAction::MoveLeft => {
                self.cursor.move_left(&self.buffer);
                self.after_cursor_move();
            }
            EditorAction::MoveRight => {
                self.cursor.move_right(&self.buffer);
                self.after_cursor_move();
            }
            EditorAction::MoveUp => {
                self.cursor.move_up(&self.buffer);
                self.after_cursor_move();
            }
            EditorAction::MoveDown => {
                self.cursor.move_down(&self.buffer);
                self.after_cursor_move();
            }
            EditorAction::MoveWordLeft => {
                self.cursor.move_word_left(&self.buffer);
                self.after_cursor_move();
            }
            EditorAction::MoveWordRight => {
                self.cursor.move_word_right(&self.buffer);
                self.after_cursor_move();
            }
            EditorAction::MoveToLineStart => {
                self.cursor.move_to_line_start();
                self.after_cursor_move();
            }
            EditorAction::MoveToLineEnd => {
                self.cursor.move_to_line_end(&self.buffer);
                self.after_cursor_move();
            }
            EditorAction::SelectLeft => {
                self.start_selection();
                self.cursor.move_left(&self.buffer);
                self.after_selection_move();
            }
            EditorAction::SelectRight => {
                self.start_selection();
                self.cursor.move_right(&self.buffer);
                self.after_selection_move();
            }
            EditorAction::SelectUp => {
                self.start_selection();
                self.cursor.move_up(&self.buffer);
                self.after_selection_move();
            }
            EditorAction::SelectDown => {
                self.start_selection();
                self.cursor.move_down(&self.buffer);
                self.after_selection_move();
            }
            EditorAction::SelectWordLeft => {
                self.start_selection();
                self.cursor.move_word_left(&self.buffer);
                self.after_selection_move();
            }
            EditorAction::SelectWordRight => {
                self.start_selection();
                self.cursor.move_word_right(&self.buffer);
                self.after_selection_move();
            }
            EditorAction::SelectToLineStart => {
                self.start_selection();
                self.cursor.move_to_line_start();
                self.after_selection_move();
            }
            EditorAction::SelectToLineEnd => {
                self.start_selection();
                self.cursor.move_to_line_end(&self.buffer);
                self.after_selection_move();
            }
            EditorAction::SelectAll => {
                self.cursor.set_position(0, self.buffer.line_len(0));
                self.selection.start(CursorPosition::new(0, 0));
                self.selection.cursor = self.cursor.position;
            }
            EditorAction::Cut => {
                let (text, _) = operations::cut_selection(
                    &mut self.buffer,
                    &mut self.cursor,
                    &mut self.selection,
                    &mut self.history,
                    clipboard,
                );
                if let Some(text) = text {
                    *paste_cache = Some(text);
                }
            }
            EditorAction::Copy => {
                let (text, _) =
                    operations::copy_selection(&self.buffer, &self.selection, clipboard);
                if let Some(text) = text {
                    *paste_cache = Some(text);
                }
            }
            EditorAction::Paste => {
                if let Some(text) = paste_cache.as_deref() {
                    let text = text.replace(['\r', '\n'], " ");
                    operations::paste(
                        &mut self.buffer,
                        &mut self.cursor,
                        &mut self.selection,
                        &mut self.history,
                        &text,
                    );
                }
            }
            EditorAction::Undo => operations::undo(
                &mut self.buffer,
                &mut self.cursor,
                &mut self.selection,
                &mut self.history,
            ),
            EditorAction::Redo => operations::redo(
                &mut self.buffer,
                &mut self.cursor,
                &mut self.selection,
                &mut self.history,
            ),
            _ => {}
        }
        None
    }

    fn after_cursor_move(&mut self) {
        self.selection.clear_and_sync(self.cursor.position);
    }

    fn start_selection(&mut self) {
        if self.selection.anchor.is_none() {
            self.selection.anchor = Some(self.cursor.position);
        }
    }

    fn after_selection_move(&mut self) {
        self.selection.cursor = self.cursor.position;
    }

    pub fn draw_scaled(&self, helpers: &DrawHelpers) {
        if !self.visible {
            return;
        }

        let dialog_width = (28 * TILE_WIDTH) as f32;
        let dialog_height = (5 * TILE_HEIGHT) as f32;
        let dialog_x = (SCREEN_WIDTH as f32 - dialog_width) / 2.0;
        let dialog_y = (SCREEN_HEIGHT as f32 - dialog_height) / 2.0;

        helpers.draw_dialog_frame(dialog_x, dialog_y, dialog_width, dialog_height);

        // Title
        let title_x = dialog_x + TILE_WIDTH as f32;
        let title_y = dialog_y + TILE_HEIGHT as f32;
        helpers.draw_text_with_shadow(&self.title, title_x, title_y, COLOR_WHITE, COLOR_DARK_GRAY);

        // Input field background
        let input_x = dialog_x + TILE_WIDTH as f32;
        let input_y = dialog_y + (3 * TILE_HEIGHT) as f32;
        let input_width = dialog_width - (2 * TILE_WIDTH) as f32;
        helpers.draw_rect(
            input_x,
            input_y,
            input_width,
            TILE_HEIGHT as f32,
            COLOR_DARK_GRAY,
        );

        let max_chars = ((input_width / TILE_WIDTH as f32) as usize).saturating_sub(1);
        let line = self.buffer.get_line(0);
        let line_len = line.chars().count();
        let scroll = self
            .cursor
            .col()
            .saturating_sub(max_chars.saturating_sub(1));
        let selection = self.selection.get_line_selection(0, &self.buffer);

        // Draw the visible portion of the text
        for (offset, c) in line.chars().skip(scroll).take(max_chars).enumerate() {
            let col = scroll + offset;
            let x = input_x + (offset as f32 * TILE_WIDTH as f32);
            let is_selected = selection.is_some_and(|(start, end)| col >= start && col < end);
            if is_selected {
                helpers.draw_rect(
                    x,
                    input_y,
                    TILE_WIDTH as f32,
                    TILE_HEIGHT as f32,
                    COLOR_WHITE,
                );
                helpers.draw_char(c, x, input_y, COLOR_BLACK);
            } else if c != ' ' {
                helpers.draw_char(c, x, input_y, COLOR_WHITE);
            }
        }

        // Cursor
        let cursor_col = self.cursor.col().min(line_len);
        let cursor_screen_col = cursor_col.saturating_sub(scroll);
        if cursor_screen_col < max_chars.max(1) {
            let cursor_x = input_x + (cursor_screen_col as f32 * TILE_WIDTH as f32);
            helpers.draw_rect(
                cursor_x,
                input_y,
                TILE_WIDTH as f32,
                TILE_HEIGHT as f32,
                COLOR_WHITE,
            );
            if let Some(c) = line.chars().nth(cursor_col) {
                if c != ' ' {
                    helpers.draw_char(c, cursor_x, input_y, COLOR_BLACK);
                }
            }
        }
    }
}

/// Confirmation dialog (yes/no)
pub struct ConfirmDialog {
    pub message: String,
    pub visible: bool,
}

impl Default for ConfirmDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl ConfirmDialog {
    pub fn new() -> Self {
        Self {
            message: String::new(),
            visible: false,
        }
    }

    pub fn show(&mut self, message: &str) {
        self.message = message.to_string();
        self.visible = true;
    }

    pub fn hide(&mut self) {
        self.visible = false;
    }

    /// Process input and return result
    pub fn update(&mut self) -> Option<DialogResult> {
        if !self.visible {
            return None;
        }

        // Check for 'y' or 'n' key presses
        if let Some(c) = get_char_pressed() {
            match c.to_ascii_lowercase() {
                'y' => {
                    self.hide();
                    return Some(DialogResult::Confirm(String::new()));
                }
                'n' => {
                    self.hide();
                    return Some(DialogResult::Reject);
                }
                _ => {}
            }
        }

        // Escape cancels the prompt (goes back to editing)
        if is_key_pressed(KeyCode::Escape) {
            self.hide();
            return Some(DialogResult::Cancel);
        }

        None
    }

    pub fn draw_scaled(&self, helpers: &DrawHelpers) {
        if !self.visible {
            return;
        }

        let dialog_width = (28 * TILE_WIDTH) as f32;
        let dialog_height = (4 * TILE_HEIGHT) as f32;
        let dialog_x = (SCREEN_WIDTH as f32 - dialog_width) / 2.0;
        let dialog_y = (SCREEN_HEIGHT as f32 - dialog_height) / 2.0;

        helpers.draw_dialog_frame(dialog_x, dialog_y, dialog_width, dialog_height);

        // Message
        let msg_x = dialog_x + TILE_WIDTH as f32;
        let msg_y = dialog_y + TILE_HEIGHT as f32;
        helpers.draw_text_with_shadow(&self.message, msg_x, msg_y, COLOR_WHITE, COLOR_DARK_GRAY);

        // Instructions
        let hint_x = dialog_x + TILE_WIDTH as f32;
        let hint_y = dialog_y + (2.5 * TILE_HEIGHT as f32);
        helpers.draw_text_with_shadow("(y/n)", hint_x, hint_y, COLOR_DARK_GRAY, COLOR_BLACK);
    }
}

#[derive(Debug, Clone)]
pub enum DialogResult {
    Confirm(String),
    Reject,
    Cancel,
}

/// Message dialog for displaying info/error messages (dismiss with any key)
pub struct MessageDialog {
    pub message: String,
    pub visible: bool,
    fresh: bool,
}

impl Default for MessageDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl MessageDialog {
    pub fn new() -> Self {
        Self {
            message: String::new(),
            visible: false,
            fresh: false,
        }
    }

    pub fn show(&mut self, message: &str) {
        self.message = message.to_string();
        self.visible = true;
        self.fresh = true;
    }

    pub fn hide(&mut self) {
        self.visible = false;
    }

    /// Process input - dismiss on any key press
    pub fn update(&mut self) -> bool {
        if !self.visible {
            return false;
        }

        // Skip the frame the dialog was shown (consume stale input)
        if self.fresh {
            self.fresh = false;
            while get_char_pressed().is_some() {}
            return false;
        }

        // Dismiss on any key press
        if is_key_pressed(KeyCode::Escape)
            || is_key_pressed(KeyCode::Enter)
            || is_key_pressed(KeyCode::Space)
            || get_char_pressed().is_some()
        {
            self.hide();
            return true;
        }

        false
    }

    pub fn draw_scaled(&self, helpers: &DrawHelpers) {
        if !self.visible {
            return;
        }

        let dialog_width = (28 * TILE_WIDTH) as f32;
        let dialog_height = (4 * TILE_HEIGHT) as f32;
        let dialog_x = (SCREEN_WIDTH as f32 - dialog_width) / 2.0;
        let dialog_y = (SCREEN_HEIGHT as f32 - dialog_height) / 2.0;

        helpers.draw_dialog_frame(dialog_x, dialog_y, dialog_width, dialog_height);

        // Message
        let msg_x = dialog_x + TILE_WIDTH as f32;
        let msg_y = dialog_y + TILE_HEIGHT as f32;
        helpers.draw_text_with_shadow(&self.message, msg_x, msg_y, COLOR_WHITE, COLOR_DARK_GRAY);

        // Instructions
        let hint_x = dialog_x + TILE_WIDTH as f32;
        let hint_y = dialog_y + (2.5 * TILE_HEIGHT as f32);
        helpers.draw_text_with_shadow(
            "(press any key)",
            hint_x,
            hint_y,
            COLOR_DARK_GRAY,
            COLOR_BLACK,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Harness {
        dialog: InputDialog,
        clipboard: operations::Clipboard,
        paste_cache: Option<String>,
    }

    impl Harness {
        fn new(text: &str) -> Self {
            let mut dialog = InputDialog::new();
            dialog.show_with_text("Find:", text);
            Self {
                dialog,
                clipboard: None,
                paste_cache: None,
            }
        }

        fn selected(text: &str) -> Self {
            let mut dialog = InputDialog::new();
            dialog.show_with_text_selected("Find:", text);
            Self {
                dialog,
                clipboard: None,
                paste_cache: None,
            }
        }

        fn apply(&mut self, action: EditorAction) -> Option<DialogResult> {
            self.dialog
                .apply_action(action, &mut self.clipboard, &mut self.paste_cache)
        }
    }

    #[test]
    fn show_with_text_selected_selects_initial_value() {
        let harness = Harness::selected("hello");

        assert_eq!(harness.dialog.text(), "hello");
        assert_eq!(harness.dialog.cursor.col(), 5);
        assert_eq!(
            harness.dialog.selection.get_text(&harness.dialog.buffer),
            Some("hello".to_string())
        );
    }

    #[test]
    fn show_with_text_does_not_select_initial_value() {
        let harness = Harness::new("hello");

        assert_eq!(harness.dialog.text(), "hello");
        assert_eq!(
            harness.dialog.selection.get_text(&harness.dialog.buffer),
            None
        );
    }

    #[test]
    fn empty_initial_value_has_no_selection() {
        let harness = Harness::selected("");

        assert_eq!(harness.dialog.text(), "");
        assert_eq!(harness.dialog.cursor.col(), 0);
        assert_eq!(
            harness.dialog.selection.get_text(&harness.dialog.buffer),
            None
        );
    }

    #[test]
    fn typing_replaces_selected_initial_value() {
        let mut harness = Harness::selected("hello");

        harness.apply(EditorAction::InsertChar('x'));

        assert_eq!(harness.dialog.text(), "x");
        assert_eq!(harness.dialog.cursor.col(), 1);
    }

    #[test]
    fn typing_inserts_at_cursor() {
        let mut harness = Harness::new("abc");

        harness.apply(EditorAction::MoveLeft);
        harness.apply(EditorAction::InsertChar('x'));

        assert_eq!(harness.dialog.text(), "abxc");
        assert_eq!(harness.dialog.cursor.col(), 3);
    }

    #[test]
    fn backspace_and_delete_edit_at_cursor() {
        let mut harness = Harness::new("abc");

        harness.apply(EditorAction::MoveLeft);
        harness.apply(EditorAction::Backspace);
        assert_eq!(harness.dialog.text(), "ac");

        harness.apply(EditorAction::Delete);
        assert_eq!(harness.dialog.text(), "a");
    }

    #[test]
    fn home_and_end_move_cursor() {
        let mut harness = Harness::new("abc");

        harness.apply(EditorAction::MoveToLineStart);
        harness.apply(EditorAction::InsertChar('x'));
        assert_eq!(harness.dialog.text(), "xabc");

        harness.apply(EditorAction::MoveToLineEnd);
        harness.apply(EditorAction::InsertChar('y'));
        assert_eq!(harness.dialog.text(), "xabcy");
    }

    #[test]
    fn shift_selection_and_typing_replaces_selection() {
        let mut harness = Harness::new("abc");

        harness.apply(EditorAction::SelectLeft);
        harness.apply(EditorAction::SelectLeft);
        harness.apply(EditorAction::InsertChar('X'));

        assert_eq!(harness.dialog.text(), "aX");
    }

    #[test]
    fn select_all_cut_and_paste() {
        let mut harness = Harness::new("abc");

        harness.apply(EditorAction::SelectAll);
        harness.apply(EditorAction::Cut);
        assert_eq!(harness.dialog.text(), "");
        assert_eq!(harness.paste_cache.as_deref(), Some("abc"));

        harness.apply(EditorAction::Paste);
        assert_eq!(harness.dialog.text(), "abc");
    }

    #[test]
    fn copy_and_paste() {
        let mut harness = Harness::new("abc");

        harness.apply(EditorAction::SelectLeft);
        harness.apply(EditorAction::Copy);
        assert_eq!(harness.paste_cache.as_deref(), Some("c"));

        harness.apply(EditorAction::MoveToLineEnd);
        harness.apply(EditorAction::Paste);
        assert_eq!(harness.dialog.text(), "abcc");
    }

    #[test]
    fn undo_and_redo() {
        let mut harness = Harness::new("abc");

        harness.apply(EditorAction::InsertChar('d'));
        assert_eq!(harness.dialog.text(), "abcd");

        harness.apply(EditorAction::Undo);
        assert_eq!(harness.dialog.text(), "abc");

        harness.apply(EditorAction::Redo);
        assert_eq!(harness.dialog.text(), "abcd");
    }

    #[test]
    fn confirm_returns_current_text() {
        let mut harness = Harness::new("abc");

        let result = harness.apply(EditorAction::DialogConfirm);

        assert!(matches!(
            result,
            Some(DialogResult::Confirm(ref text)) if text == "abc"
        ));
        assert!(!harness.dialog.visible);
    }

    #[test]
    fn paste_flattens_newlines() {
        let mut harness = Harness::new("");
        harness.paste_cache = Some("a\nb\r\nc".to_string());

        harness.apply(EditorAction::Paste);

        assert_eq!(harness.dialog.text(), "a b  c");
        assert_eq!(harness.dialog.cursor.col(), 6);
    }
}

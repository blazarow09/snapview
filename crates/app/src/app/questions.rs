//! Dialogs inside the window.

use super::App;
use crate::ui::dialog::Dialog;
use crate::ui::resize_form::ResizeForm;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

type Answer = Box<dyn FnOnce(&mut App, usize, Dialog)>;

pub(super) struct Question {
    pub dialog: Dialog,
    /// Gets the number of the button and the dialog as it was then.
    answer: Answer,
}

impl App {
    pub(super) fn question(
        &mut self,
        title: &str,
        body: String,
        buttons: &'static [&'static str],
        answer: impl FnOnce(&mut App, usize) + 'static,
    ) {
        let dialog = Dialog {
            title: title.into(),
            body,
            buttons,
            form: None,
        };
        self.show_question(dialog, move |app, button, _| answer(app, button));
    }

    fn show_question(
        &mut self,
        dialog: Dialog,
        answer: impl FnOnce(&mut App, usize, Dialog) + 'static,
    ) {
        self.close_popups();
        self.focus = None;
        self.question = Some(Question {
            dialog,
            answer: Box::new(answer),
        });
        self.invalidate();
    }

    pub(super) fn answer(&mut self, button: usize) {
        if let Some(Question { dialog, answer }) = self.question.take() {
            self.focus = None;
            answer(self, button, dialog);
            self.invalidate();
        }
    }

    pub(super) fn ask_for_size(
        &mut self,
        width: u32,
        height: u32,
        then: impl FnOnce(&mut App, u32, u32) + 'static,
    ) {
        let dialog = Dialog {
            title: "Resize image".into(),
            body: format!(
                "It is {width} \u{d7} {height} pixels now. The result is saved as a new file."
            ),
            buttons: &["Save as", "Cancel"],
            form: Some(ResizeForm::new(width, height)),
        };
        self.show_question(dialog, move |app, button, dialog| {
            if let (0, Some(Ok((width, height)))) = (button, dialog.form.map(|f| f.size())) {
                then(app, width, height);
            }
        });
    }

    pub(super) fn form(&mut self) -> Option<&mut ResizeForm> {
        self.question.as_mut()?.dialog.form.as_mut()
    }

    /// Keys while a dialog is open, apart from those that move the focus.
    pub(super) fn dialog_key(&mut self, key: VIRTUAL_KEY) {
        let Some(question) = &self.question else {
            return;
        };
        let last = question.dialog.buttons.len() - 1;
        match key {
            VK_ESCAPE => self.answer(last),
            VK_RETURN if self.is_usable(crate::ui::control::Action::Answer(0)) => self.answer(0),
            VK_BACK | VK_DELETE => {
                self.form().into_iter().for_each(ResizeForm::backspace);
            }
            VIRTUAL_KEY(code) => {
                let digit = match code {
                    0x30..=0x39 => code - 0x30,
                    0x60..=0x69 => code - 0x60,
                    _ => return,
                };
                self.form().into_iter().for_each(|f| f.digit(digit as u8));
            }
        }
        self.invalidate();
    }
}

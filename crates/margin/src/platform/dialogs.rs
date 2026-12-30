use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult};
use std::path::PathBuf;

pub fn tell(message: &str) {
    MessageDialog::new().set_title("Margin").set_description(message).show();
}

/// Asks without holding anything up, and calls `yes` if that is the answer.
pub fn ask(question: &str, yes: impl FnOnce() + Send + 'static) {
    let dialog = MessageDialog::new().set_title("Margin").set_description(question).set_buttons(MessageButtons::YesNo);
    std::thread::spawn(move || {
        if dialog.show() == MessageDialogResult::Yes {
            yes();
        }
    });
}

pub fn pick_files(each: impl Fn(PathBuf) + Send + 'static) {
    std::thread::spawn(move || {
        let dialog = FileDialog::new().add_filter("Markdown", &crate::window::MARKDOWN).add_filter("All files", &["*"]);
        dialog.pick_files().unwrap_or_default().into_iter().for_each(each);
    });
}

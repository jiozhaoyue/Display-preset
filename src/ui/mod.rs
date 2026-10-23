//! Slint view models and the event bridge between UI and platform backends.

slint::include_modules!();

pub fn create_main_window() -> Result<MainWindow, slint::PlatformError> {
    MainWindow::new()
}

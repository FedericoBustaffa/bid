//! Everything the tutor does that doesn't need a window.

pub mod abilities;
pub mod antigravity;
pub mod chatgpt;
pub mod claude_code;
pub mod coding;
pub mod config;
pub mod exam;
pub mod export;
pub mod finder;
pub mod folder;
pub mod import;
pub mod learner;
pub mod lesson;
mod log;
pub mod material;
pub mod provider;
pub mod notes;
pub mod render;
pub mod sandbox;
pub mod session;
pub mod sync;
pub mod view;
pub mod visual;
pub mod voice;
pub mod companion;
pub mod handwriting;
pub mod helper;
pub mod library;

/// Keeps a console window from flashing when the app starts another program on Windows.
#[cfg(windows)]
fn quiet(command: &mut std::process::Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
}

//! Desktop integration: clipboard, synthetic input, layout switching,
//! focused app.

pub mod clipboard;
pub mod desktop;
pub mod gnome;
pub mod kde;
pub mod keys;
pub mod kwin;
pub mod wlroots;
pub mod x11;
mod x11clip;

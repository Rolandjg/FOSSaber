//! User command-line arguments (after `--`), for desktop test runs.
//!
//! On a debug build the lines of `user://debug_args.txt` are added too, so the same test flags
//! work on a Quest, where the app can't be given a command line
//! (`tools/quest_args.sh --demo` writes the file; `tools/quest_args.sh` clears it).

use std::sync::OnceLock;

use godot::classes::{FileAccess, Os};
use godot::obj::Singleton;

const ARGS_FILE: &str = "user://debug_args.txt";

/// All user args: the real command line, then the debug args file.
pub fn args() -> Vec<String> {
    let mut args: Vec<String> = Os::singleton().get_cmdline_user_args().as_slice().iter().map(|a| a.to_string()).collect();
    args.extend(file_args().iter().cloned());
    args
}

/// The debug args file, read once.
fn file_args() -> &'static [String] {
    static ARGS: OnceLock<Vec<String>> = OnceLock::new();
    ARGS.get_or_init(|| {
        if !Os::singleton().is_debug_build() || !FileAccess::file_exists(ARGS_FILE) {
            return Vec::new();
        }
        let text = FileAccess::get_file_as_string(ARGS_FILE).to_string();
        let args: Vec<String> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_string).collect();
        if !args.is_empty() {
            godot::global::godot_print!("[cmdline] from {ARGS_FILE}: {args:?}");
        }
        args
    })
}

/// `--name` was given.
pub fn flag(name: &str) -> bool {
    args().iter().any(|a| a == name)
}

/// The value of `--name=value`.
pub fn value(name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    args().iter().find_map(|a| a.strip_prefix(&prefix).map(str::to_string))
}

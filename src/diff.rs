use crate::core;
use std::{
    env,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

// Only called while Screen has restored the user's normal terminal.
pub fn show(dir: &Path, range: &str) -> Option<String> {
    let mut command = Command::new("git");
    let path = core::safe_path();
    if path.is_empty() {
        return Some("No trusted Git search path".into());
    }
    command.env("PATH", path).env("GIT_OPTIONAL_LOCKS", "0");
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
    ] {
        command.env_remove(name);
    }
    if let Some(root) = env::var_os("PEFLEET_SANDBOX") {
        let Ok(root) = std::fs::canonicalize(root) else {
            return Some("Invalid sandbox".into());
        };
        let Ok(target) = dir.canonicalize() else {
            return Some("Missing worktree".into());
        };
        if !target.starts_with(&root) {
            return Some("Worktree outside sandbox".into());
        }
        if let Some(parent) = root.parent() {
            let mut ceiling = parent.as_os_str().to_owned();
            if let Some(before) = env::var_os("GIT_CEILING_DIRECTORIES").filter(|s| !s.is_empty()) {
                ceiling.push(":");
                ceiling.push(before);
            }
            command.env("GIT_CEILING_DIRECTORIES", ceiling);
        }
    }
    command.arg("-C").arg(dir).args([
        "-c",
        "safe.bareRepository=explicit",
        "diff",
        "--no-ext-diff",
        "--no-textconv",
    ]);
    let run = |quiet| {
        // Reuse just the fixed arguments, keeping the range a single operand.
        let mut git = Command::new(command.get_program());
        git.args(command.get_args());
        for (key, value) in command.get_envs() {
            if let Some(v) = value {
                git.env(key, v);
            } else {
                git.env_remove(key);
            }
        }
        if quiet {
            git.arg("--quiet");
        }
        git.args([range, "--"]).status()
    };
    match run(true).map(|s| s.code()) {
        Ok(Some(0)) => return Some("No changes. Nothing committed yet, or already merged.".into()),
        Ok(Some(1)) => {}
        Ok(None) => return None,
        _ => return Some("Cannot check Git changes".into()),
    }
    let start = Instant::now();
    match run(false) {
        Ok(s) if start.elapsed() > Duration::from_secs(2) && s.code().is_none_or(|n| n == 0) => {
            None
        }
        Ok(_) => Some(String::new()),
        Err(_) => Some("Cannot run git diff".into()),
    }
}

use crate::{Error, Result, process::Producer};
use serde_json::Value;
use std::{env, ffi::OsString, fs, os::unix::fs::MetadataExt, path::PathBuf, process::Command};

pub fn safe_path() -> OsString {
    let here = env::current_dir().and_then(fs::canonicalize).ok();
    let path = env::var_os("PATH").unwrap_or_default();
    let dirs = env::split_paths(&path)
        .filter(|p| p.is_absolute())
        .filter_map(|p| p.canonicalize().ok())
        .filter(|p| {
            p.is_dir()
                && here
                    .as_ref()
                    .is_some_and(|cwd| p != cwd && (cwd.parent().is_none() || !p.starts_with(cwd)))
        });
    // An empty PATH component would re-enable lookup in the current directory.
    env::join_paths(dirs)
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/dev/null".into())
}

pub fn state() -> Result<Command> {
    let invalid = || {
        Error(1,"install pefleet beside pefleet-dashboard or set PEFLEET_DASHBOARD_CORE to its trusted absolute path".into())
    };
    let exe = env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| invalid())?;
    let path = env::var_os("PEFLEET_DASHBOARD_CORE")
        .map(PathBuf::from)
        .unwrap_or_else(|| exe.with_file_name("pefleet"));
    if !path.is_absolute() {
        return Err(invalid());
    }
    let path = path.canonicalize().map_err(|_| invalid())?;
    let m = path.metadata().map_err(|_| invalid())?;
    let own = exe.metadata().map_err(|_| invalid())?;
    if !m.is_file() || m.mode() & 0o111 == 0 || (m.dev(), m.ino()) == (own.dev(), own.ino()) {
        return Err(invalid());
    }
    let mut command = Command::new(path);
    command.env("PATH", safe_path()).arg("state");
    Ok(command)
}

pub fn incompatible() -> Error {
    Error(
        1,
        "incompatible pefleet state response. Check the installed pefleet version.".into(),
    )
}

pub fn validate(v: &Value) -> Result<&str> {
    let q = &v["queue"];
    if !v["as_of"].is_i64()
        || !v["goals"].is_array()
        || !q["name"].is_string()
        || !q
            .get("problem")
            .is_some_and(|x| x.is_null() || x.is_string())
    {
        return Err(incompatible());
    }
    q["home"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(incompatible)
}

pub fn warning() {
    eprintln!("pefleet-dashboard: pefleet reported diagnostics. Inspect pefleet state privately.")
}

pub fn html() -> Result<()> {
    let mut bytes = Vec::new();
    let warned = std::cell::Cell::new(false);
    let code = Producer::start(&mut state()?)?.pump(
        crate::stop::requested,
        |b| {
            bytes.extend_from_slice(b);
            Ok(())
        },
        || warned.set(true),
    )?;
    if crate::stop::requested() {
        return Ok(());
    }
    let failure = || Error(code, "pefleet state failed".into());
    let v = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(|v| validate(v).is_ok());
    if code != 0
        && !(code == 1
            && v.as_ref()
                .is_some_and(|v| v["queue"]["problem"].is_string()))
    {
        return Err(failure());
    }
    let state = v.ok_or_else(incompatible)?;
    crate::print_out(&crate::dashboard::page(&state))?;
    if code != 0 {
        return Err(failure());
    }
    if warned.get() {
        warning()
    }
    Ok(())
}

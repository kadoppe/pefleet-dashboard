mod core;
mod dashboard;
mod diff;
mod process;
mod screen;
mod stop;
mod stream;
mod top;

use std::{
    env,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    sync::atomic::Ordering,
};

const HELP:&str="Usage: pefleet-dashboard top [--all | --from FILE] [--no-text] [--still] [--ascii] [--terminal-colors]
       pefleet-dashboard html
       pefleet-dashboard --version

Live views use pefleet beside this executable or absolute PEFLEET_DASHBOARD_CORE.
Use --no-text to hide tool text. Reasons, names and diffs may still be sensitive.";

#[derive(Debug)]
struct Error(u8, String);
impl From<String> for Error {
    fn from(s: String) -> Self {
        Self(1, s)
    }
}
type Result<T> = std::result::Result<T, Error>;

fn local_time(t: i64) -> String {
    // SAFETY: localtime_r initializes the caller-owned tm on success.
    unsafe {
        let mut tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return "Unknown".into();
        }
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            i64::from(tm.tm_year) + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

fn print_out(text: &str) -> Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())
        .and_then(|_| out.flush())
        .map_err(|_| Error(1, "cannot write output".into()))
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    match command.as_deref().and_then(|a| a.to_str()) {
        Some("help" | "-h" | "--help") if args.len() == 0 => print_out(&format!("{HELP}\n")),
        Some("--version") if args.len() == 0 => print_out(concat!(
            "pefleet-dashboard ",
            env!("CARGO_PKG_VERSION"),
            "\n"
        )),
        Some("html") if args.len() == 0 => core::html(),
        Some("top") => {
            let mut wishes = top::Wishes {
                sandbox: env::var_os("PEFLEET_SANDBOX").is_some(),
                ..Default::default()
            };
            let (mut all, mut texts, mut path) = (false, true, None);
            while let Some(word) = args.next() {
                match word.to_str() {
                    Some("--all") => all = true,
                    Some("--from") if path.is_none() => {
                        path = Some(PathBuf::from(
                            args.next()
                                .filter(|v| !v.is_empty())
                                .ok_or_else(|| "missing FILE".to_owned())?,
                        ))
                    }
                    Some("--still") => wishes.still = true,
                    Some("--ascii") => wishes.ascii = true,
                    Some("--terminal-colors") => wishes.scheme = true,
                    Some("--no-text") => texts = false,
                    _ => return Err(HELP.to_string().into()),
                }
            }
            if all && path.is_some() {
                return Err("use either --all or --from".to_owned().into());
            }
            if !top::has_terminal() {
                return Err(
                    "top requires terminal input and output. Use pefleet state for JSON."
                        .to_owned()
                        .into(),
                );
            }
            let from = match path {
                Some(path) => top::From::File { path, texts },
                None => top::From::Live(stream::Live::start(all, texts)?),
            };
            top::run(from, &wishes, local_time, &diff::show)?;
            Ok(())
        }
        _ => Err(Error(2, HELP.into())),
    }
}

fn main() -> ExitCode {
    let interrupted = stop::listen_all();
    let result = run();
    if interrupted.load(Ordering::Relaxed) {
        return ExitCode::from(stop::exit_code() as u8);
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Error(code, message)) => {
            eprintln!(
                "pefleet-dashboard: {}",
                message
                    .chars()
                    .filter(|c| !c.is_control() || *c == '\n')
                    .collect::<String>()
            );
            ExitCode::from(code)
        }
    }
}

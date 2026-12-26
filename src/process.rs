//! The only children we own are started in their own process group.
//! Always close the pipes before waiting for a stream producer to stop.
use crate::{Error, Result};
use std::{
    io::{self, Read},
    os::unix::{
        io::AsRawFd,
        process::{CommandExt, ExitStatusExt},
    },
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub struct Producer(Child);

fn nonblocking(pipe: &impl AsRawFd) -> io::Result<()> {
    let fd = pipe.as_raw_fd();
    // SAFETY: the pipe owns the descriptor throughout both calls.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn read(reader: &mut impl Read, buf: &mut [u8]) -> Result<Option<usize>> {
    match reader.read(buf) {
        Ok(n) => Ok(Some(n)),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ) =>
        {
            Ok(None)
        }
        Err(_) => Err(Error(1, "cannot read pefleet output".into())),
    }
}

impl Producer {
    pub fn start(command: &mut Command) -> Result<Self> {
        // File mode may be waiting in open(2) on a FIFO before Screen opens.
        // Keep normal signal dispositions until we own a child or a screen.
        crate::stop::listen_all();
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(|_| {
                Error(
                    1,
                    "cannot start pefleet. Check PEFLEET_DASHBOARD_CORE.".into(),
                )
            })?;
        Ok(Self(child))
    }

    pub fn pump(
        mut self,
        cancel: impl Fn() -> bool,
        mut receive: impl FnMut(&[u8]) -> Result<()>,
        warn: impl Fn(),
    ) -> Result<u8> {
        let mut out = self.0.stdout.take().unwrap();
        let mut err = self.0.stderr.take().unwrap();
        nonblocking(&out)
            .and_then(|_| nonblocking(&err))
            .map_err(|_| Error(1, "cannot configure state pipes".into()))?;
        let mut buf = [0; 32768];
        let mut status = None;
        let mut closed = None;
        loop {
            if cancel() {
                return Ok(0);
            }
            let stderr = read(&mut err, &mut buf)?;
            if stderr.is_some_and(|n| n > 0) {
                warn()
            }
            let stdout = read(&mut out, &mut buf)?;
            if let Some(n @ 1..) = stdout {
                receive(&buf[..n])?;
            }
            if status.is_none() {
                status = self
                    .0
                    .try_wait()
                    .map_err(|_| Error(1, "cannot wait for pefleet".into()))?;
                if status.is_some() {
                    continue;
                }
            }
            if stdout == Some(0)
                && closed.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(1)
            {
                return Err(Error(1, "pefleet closed stdout without exiting".into()));
            }
            if !matches!(stdout, Some(1..)) && !matches!(stderr, Some(1..)) {
                if let Some(exit) = status {
                    return Ok(exit
                        .code()
                        .unwrap_or_else(|| 128 + exit.signal().unwrap_or(0))
                        as u8);
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    fn finished(&mut self) -> bool {
        let start = Instant::now();
        loop {
            if !matches!(self.0.try_wait(), Ok(None)) {
                return true;
            }
            if start.elapsed() >= Duration::from_millis(500) {
                return false;
            }
            thread::sleep(Duration::from_millis(10))
        }
    }
}

impl Drop for Producer {
    fn drop(&mut self) {
        drop(self.0.stdout.take());
        drop(self.0.stderr.take());
        for sig in [libc::SIGTERM, libc::SIGKILL] {
            if self.finished() {
                return;
            }
            // SAFETY: the unreaped child leads the group we created above.
            unsafe {
                libc::kill(-(self.0.id() as i32), sig);
            }
        }
        let _ = self.0.wait();
    }
}

//! The editor owns process launch. Both peers use the same GPU slot layout.
use crate::ipc::invalid;
use std::io;
pub use xrack::engine::frames::*;

pub fn spawn(
    exe: &std::path::Path,
    store: Option<&Frames>,
) -> io::Result<(std::process::Child, Reader, Writer)> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.arg("--studio-ipc")
        .env_remove("XRACK_STAGE_PATH")
        .env_remove("XRACK_FRAME_FD")
        .stderr(Stdio::inherit());
    #[cfg(windows)]
    if let Some(path) = store.and_then(Frames::path) {
        cmd.env("XRACK_STAGE_PATH", path);
    }
    #[cfg(unix)]
    if let Some(store) = store {
        use std::os::{fd::OwnedFd, unix::net::UnixStream};
        let (parent, child) = UnixStream::pair()?;
        let reader = parent.try_clone()?;
        let process = cmd
            .env("XRACK_FRAME_FD", "stdin-v1")
            .stdin(store.file()?)
            .stdout(Stdio::from(OwnedFd::from(child)))
            .spawn()?;
        return Ok((process, Box::new(reader), Box::new(parent)));
    }
    let _ = store;
    let mut process = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let input = process
        .stdout
        .take()
        .ok_or_else(|| invalid("Missing player output"))?;
    let output = process
        .stdin
        .take()
        .ok_or_else(|| invalid("Missing player input"))?;
    Ok((process, Box::new(input), Box::new(output)))
}

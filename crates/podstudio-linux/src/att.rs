//! Reads and writes the headphones' custom Transparency.
//!
//! The channel is opened for each change and closed right after. AirPods Pro 3 have been seen
//! to disconnect after half a minute if it's opened before their sound channel, so this is only
//! for when they're already playing in stereo.

use crate::bluez;
use crate::l2cap::connect_psm;
use podstudio_core::transparency::{Transparency, ATT_PSM, HANDLE};
use podstudio_core::Failure;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};

const READ: u8 = 0x0A;
const READ_REPLY: u8 = 0x0B;
const WRITE: u8 = 0x12;
const WRITE_REPLY: u8 = 0x13;
const ERROR: u8 = 0x01;

/// Sends a request and waits for its answer, letting notifications go by.
fn ask(fd: &OwnedFd, request: &[u8], reply: u8) -> io::Result<Vec<u8>> {
    let sent = unsafe { libc::send(fd.as_raw_fd(), request.as_ptr().cast(), request.len(), 0) };
    if sent < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buf = [0u8; 512];
    for _ in 0..16 {
        let n = unsafe { libc::recv(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
        match n {
            0 => break,
            n if n < 0 => return Err(io::Error::last_os_error()),
            n if buf[0] == reply => return Ok(buf[1..n as usize].to_vec()),
            _ if buf[0] == ERROR && buf[1] == request[0] => {
                return Err(io::Error::other(format!("refused: {:02x}", buf[4])));
            }
            _ => {}
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

fn read(fd: &OwnedFd) -> io::Result<Transparency> {
    let [low, high] = HANDLE.to_le_bytes();
    let data = ask(fd, &[READ, low, high], READ_REPLY)?;
    Transparency::parse(&data).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn write(fd: &OwnedFd, value: &Transparency) -> io::Result<()> {
    let [low, high] = HANDLE.to_le_bytes();
    let mut request = vec![WRITE, low, high];
    request.extend(value.to_bytes());
    ask(fd, &request, WRITE_REPLY).map(drop)
}

/// Reads the settings, changes them if asked to, and returns how they ended up.
fn exchange(fd: &OwnedFd, new: Option<&Transparency>) -> io::Result<Transparency> {
    let now = read(fd)?;
    let Some(new) = new else { return Ok(now) };
    write(fd, &now.with(new))?;
    read(fd)
}

pub async fn transparency(mac: &str, new: Option<Transparency>) -> Result<Transparency, Failure> {
    // Once BlueZ has found the headphones' services it has the channel, and there's only one.
    if let Some(service) = bluez::Characteristic::transparency(mac).await {
        let read = || async { Transparency::parse(&service.read().await?) };
        let now = read().await.ok_or(Failure::TransparencyFailed)?;
        let Some(new) = new else { return Ok(now) };
        service.write(&now.with(&new).to_bytes()).await.ok_or(Failure::TransparencyFailed)?;
        return read().await.ok_or(Failure::TransparencyFailed);
    }
    let mac = mac.to_string();
    tokio::task::spawn_blocking(move || {
        connect_psm(&mac, ATT_PSM, None).and_then(|fd| exchange(&fd, new.as_ref()))
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or(Failure::TransparencyFailed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::FromRawFd;

    /// Headphones that hold `stored`, or refuse to show it.
    fn headphones(mut stored: Vec<u8>, refuse: bool) -> OwnedFd {
        let mut fds = [0; 2];
        assert_eq!(unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET, 0, fds.as_mut_ptr()) }, 0);
        let (ours, theirs) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        std::thread::spawn(move || loop {
            let mut buf = [0u8; 512];
            let n = unsafe { libc::recv(theirs.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n <= 0 {
                return;
            }
            assert_eq!(buf[1..3], [0x18, 0]);
            // A notification can come at any time.
            let send = |pkt: &[u8]| unsafe { libc::send(theirs.as_raw_fd(), pkt.as_ptr().cast(), pkt.len(), 0) };
            send(&[0x1B, 0x2A, 0, 1]);
            match buf[0] {
                op if refuse => send(&[ERROR, op, 0x18, 0, 0x0E]),
                READ => send(&[&[READ_REPLY], &stored[..]].concat()),
                _ => {
                    stored = buf[3..n as usize].to_vec();
                    send(&[WRITE_REPLY])
                }
            };
        });
        ours
    }

    #[test]
    fn changes_only_what_was_asked() {
        let mut stored = Transparency::default();
        stored.left.eq = [2.0; 8];
        let fd = headphones(stored.to_bytes(), false);
        assert_eq!(exchange(&fd, None).unwrap(), stored);
        let mut new = Transparency { enabled: true, ..Default::default() };
        new.right.amplification = 0.5;
        let after = exchange(&fd, Some(&new)).unwrap();
        assert!(after.enabled);
        assert_eq!((after.right.amplification, after.left.eq), (0.5, [2.0; 8]));
    }

    #[test]
    fn says_so_when_they_refuse() {
        assert!(exchange(&headphones(Vec::new(), true), None).is_err());
    }
}

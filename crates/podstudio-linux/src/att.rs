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
use std::time::Duration;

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

/// Something the headphones keep, as bytes.
trait Setting: Sized {
    const HANDLE: u16;
    fn parse(data: &[u8]) -> Option<Self>;
    /// What to send to end up with `new`, keeping whatever the app doesn't show.
    fn bytes(self, new: &Self) -> Vec<u8>;
}

impl Setting for Transparency {
    const HANDLE: u16 = HANDLE;
    fn parse(data: &[u8]) -> Option<Self> {
        Transparency::parse(data)
    }
    fn bytes(self, new: &Self) -> Vec<u8> {
        self.with(new).to_bytes()
    }
}

/// Whether sudden loud sounds around are softened, and whatever some models send after it.
#[derive(Clone)]
struct LoudSounds(bool, Vec<u8>);

impl Setting for LoudSounds {
    const HANDLE: u16 = 0x001B;
    fn parse(data: &[u8]) -> Option<Self> {
        match data {
            [on @ (0 | 1), rest @ ..] if matches!(rest.len(), 0 | 3) => {
                Some(Self(*on == 1, rest.to_vec()))
            }
            _ => None,
        }
    }
    fn bytes(self, new: &Self) -> Vec<u8> {
        [&[new.0.into()], self.1.as_slice()].concat()
    }
}

fn read<T: Setting>(fd: &OwnedFd) -> io::Result<T> {
    let [low, high] = T::HANDLE.to_le_bytes();
    let data = ask(fd, &[READ, low, high], READ_REPLY)?;
    T::parse(&data).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// Reads the setting, changes it if asked to, and returns how it ended up.
fn exchange<T: Setting>(fd: &OwnedFd, new: Option<&T>) -> io::Result<T> {
    let now: T = read(fd)?;
    let Some(new) = new else { return Ok(now) };
    let [low, high] = T::HANDLE.to_le_bytes();
    let mut request = vec![WRITE, low, high];
    request.extend(now.bytes(new));
    ask(fd, &request, WRITE_REPLY)?;
    read(fd)
}

async fn through_bluez<T: Setting>(at: &bluez::Characteristic, new: Option<&T>) -> Option<T> {
    let now = T::parse(&at.read().await?)?;
    let Some(new) = new else { return Some(now) };
    at.write(&now.bytes(new)).await?;
    T::parse(&at.read().await?)
}

async fn once<T: Setting + Send + 'static>(mac: &str, new: Option<T>) -> Option<T> {
    // BlueZ may have the channel, and there's only one. It also remembers the services of an
    // earlier connection without having it: then it can't read them.
    if let Some(at) = bluez::Characteristic::find(mac, T::HANDLE).await {
        if let Some(now) = through_bluez(&at, new.as_ref()).await {
            return Some(now);
        }
    }
    let mac = mac.to_string();
    tokio::task::spawn_blocking(move || {
        connect_psm(&mac, ATT_PSM, None).and_then(|fd| exchange(&fd, new.as_ref()))
    })
    .await
    .ok()?
    .ok()
}

/// Now and then they don't take a change, or the channel, the first time.
const AGAIN_IN: Duration = Duration::from_millis(400);

async fn setting<T>(mac: &str, new: Option<T>, took: fn(&T, &T) -> bool) -> Result<T, Failure>
where
    T: Setting + Clone + Send + 'static,
{
    let done = |now: &T| new.as_ref().is_none_or(|new| took(now, new));
    if let Some(now) = once(mac, new.clone()).await.filter(done) {
        return Ok(now);
    }
    tokio::time::sleep(AGAIN_IN).await;
    once(mac, new.clone()).await.filter(done).ok_or(Failure::TransparencyFailed)
}

pub async fn transparency(mac: &str, new: Option<Transparency>) -> Result<Transparency, Failure> {
    // They round what they're given.
    setting(mac, new, |now, new| now.enabled == new.enabled).await
}

pub async fn loud_sounds(mac: &str, new: Option<bool>) -> Result<bool, Failure> {
    let new = new.map(|on| LoudSounds(on, Vec::new()));
    setting(mac, new, |now, new| now.0 == new.0).await.map(|LoudSounds(on, _)| on)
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
            assert!(matches!(buf[1..3], [0x18 | 0x1B, 0]));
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
        assert_eq!(exchange::<Transparency>(&fd, None).unwrap(), stored);
        let mut new = Transparency { enabled: true, ..Default::default() };
        new.right.amplification = 0.5;
        let after = exchange(&fd, Some(&new)).unwrap();
        assert!(after.enabled);
        assert_eq!((after.right.amplification, after.left.eq), (0.5, [2.0; 8]));
    }

    #[test]
    fn softens_loud_sounds() {
        for rest in [vec![], vec![0, 7, 0]] {
            let fd = headphones([&[0], &rest[..]].concat(), false);
            assert!(!exchange::<LoudSounds>(&fd, None).unwrap().0);
            let after = exchange(&fd, Some(&LoudSounds(true, Vec::new()))).unwrap();
            assert_eq!((after.0, after.1), (true, rest));
        }
    }

    #[test]
    fn says_so_when_they_refuse() {
        assert!(exchange::<Transparency>(&headphones(Vec::new(), true), None).is_err());
        // Headphones without it keep something else there.
        assert!(exchange::<LoudSounds>(&headphones(vec![1, 2, 3], false), None).is_err());
    }
}

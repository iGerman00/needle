//! One Needle at a time. Starting it again calls up the open window and hands
//! over any files, which also makes the plain command a quick key anywhere.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

const PATIENCE: Duration = Duration::from_millis(1500);
const LONGEST: u64 = 4 << 20;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Call {
    pub paths: Vec<PathBuf>,
    /// Permission from the desktop to come to the front.
    pub token: Option<String>,
}

pub enum Claim {
    /// This is the only Needle; calls arrive here.
    First(Listener),
    /// Another one is open and has taken over.
    HandedOver,
    /// Working out who is first failed; carry on alone.
    Alone,
}

fn hand_over(mut s: impl Read + Write, call: &Call, secret: &str) -> io::Result<()> {
    let body = serde_json::to_vec(call)?;
    s.write_all(secret.as_bytes())?;
    s.write_all(&(body.len() as u32).to_le_bytes())?;
    s.write_all(&body)?;
    s.read_exact(&mut [0])
}

fn take(mut s: impl Read + Write, secret: &str) -> io::Result<Call> {
    let mut given = vec![0; secret.len()];
    s.read_exact(&mut given)?;
    if given != secret.as_bytes() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut size = [0; 4];
    s.read_exact(&mut size)?;
    let mut body = Vec::new();
    Read::by_ref(&mut s).take((u32::from_le_bytes(size) as u64).min(LONGEST)).read_to_end(&mut body)?;
    let call = serde_json::from_slice(&body)?;
    s.write_all(&[1])?;
    Ok(call)
}

#[cfg(unix)]
mod door {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};

    pub struct Listener(UnixListener);

    fn place() -> PathBuf {
        dirs::runtime_dir().unwrap_or_else(|| crate::settings::cache_file().with_file_name("")).join("needle.sock")
    }

    pub fn claim(call: &Call) -> Claim {
        let place = place();
        if let Ok(s) = UnixStream::connect(&place) {
            let _ = s.set_read_timeout(Some(PATIENCE));
            let _ = s.set_write_timeout(Some(PATIENCE));
            return if hand_over(s, call, "").is_ok() { Claim::HandedOver } else { Claim::Alone };
        }
        // Nobody answers: left over from a crash.
        let _ = std::fs::remove_file(&place);
        if let Some(dir) = place.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match UnixListener::bind(&place) {
            Ok(l) => {
                let _ = std::fs::set_permissions(&place, std::fs::Permissions::from_mode(0o600));
                Claim::First(Listener(l))
            }
            Err(_) => Claim::Alone,
        }
    }

    impl Listener {
        pub fn next(&self) -> Option<Call> {
            let (s, _) = self.0.accept().ok()?;
            s.set_read_timeout(Some(PATIENCE)).ok()?;
            s.set_write_timeout(Some(PATIENCE)).ok()?;
            take(s, "").ok()
        }
    }
}

#[cfg(not(unix))]
mod door {
    use super::*;
    use std::hash::{BuildHasher, Hasher, RandomState};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    pub struct Listener(TcpListener, String);

    /// Holds the port and a secret, so only programs run by the same person get in.
    fn place() -> PathBuf {
        crate::settings::cache_file().with_file_name("needle.port")
    }

    pub fn claim(call: &Call) -> Claim {
        let place = place();
        if let Ok(text) = std::fs::read_to_string(&place)
            && let Some((port, secret)) = text.split_once(' ')
            && let Ok(port) = port.parse::<u16>()
            && let Ok(s) = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_millis(300))
        {
            let _ = s.set_read_timeout(Some(PATIENCE));
            let _ = s.set_write_timeout(Some(PATIENCE));
            if hand_over(s, call, secret).is_ok() {
                return Claim::HandedOver;
            }
        }
        let open = || -> io::Result<Listener> {
            let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
            let part = || RandomState::new().build_hasher().finish();
            let secret = format!("{:016x}{:016x}", part(), part());
            if let Some(dir) = place.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&place, format!("{} {secret}", l.local_addr()?.port()))?;
            Ok(Listener(l, secret))
        };
        open().map_or(Claim::Alone, Claim::First)
    }

    impl Listener {
        pub fn next(&self) -> Option<Call> {
            let (s, _) = self.0.accept().ok()?;
            s.set_read_timeout(Some(PATIENCE)).ok()?;
            s.set_write_timeout(Some(PATIENCE)).ok()?;
            take(s, &self.1).ok()
        }
    }
}

pub use door::{Listener, claim};

//! Minimal Wayland client for gamescope's private `gamescope_control` protocol.
//!
//! Each `request_app_performance_stats` is answered once, when that app's next new frame
//! reaches the screen, so asking again after every answer follows the whole stream.
//! mangoapp's message queue looks simpler, but it delivers each frame to one reader only
//! and the performance overlay is already waiting on it.

use std::env;
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::Result;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);

const CONTROL_INTERFACE: &str = "gamescope_control";
/// First version with `request_app_performance_stats`.
const CONTROL_VERSION: u32 = 6;

// Object ids. The server requires new ids to be handed out in order.
const DISPLAY: u32 = 1;
const REGISTRY: u32 = 2;
const CALLBACK: u32 = 3;
const CONTROL: u32 = 4;

// Opcodes: a message's position in its interface's protocol XML.
const DISPLAY_SYNC: u16 = 0;
const DISPLAY_GET_REGISTRY: u16 = 1;
const DISPLAY_ERROR: u16 = 0;
const REGISTRY_BIND: u16 = 0;
const REGISTRY_GLOBAL: u16 = 0;
const CALLBACK_DONE: u16 = 0;
const CONTROL_REQUEST_STATS: u16 = 6;
const CONTROL_STATS: u16 = 3;

/// The session's socket. A Decky backend may run without the session's environment, so
/// this falls back to where SteamOS puts it: uid 1000's runtime directory.
pub(crate) fn default_socket() -> PathBuf {
    let dir = env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/run/user/1000".into());
    let name = env::var_os("GAMESCOPE_WAYLAND_DISPLAY").unwrap_or_else(|| "gamescope-0".into());
    Path::new(&dir).join(name)
}

/// A connection following one app's frames.
pub(crate) struct FrameStream {
    socket: UnixStream,
    app_id: u32,
}

impl FrameStream {
    /// Binds the control interface and asks for the first frame.
    pub(crate) fn start(socket: UnixStream, app_id: u32) -> Result<Self> {
        socket.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
        let mut stream = Self { socket, app_id };
        stream.send(DISPLAY, DISPLAY_GET_REGISTRY, &REGISTRY.to_ne_bytes())?;
        stream.send(DISPLAY, DISPLAY_SYNC, &CALLBACK.to_ne_bytes())?;

        let (name, version) = stream.find_control()?;
        if version < CONTROL_VERSION {
            return Err(io::Error::new(
                ErrorKind::Unsupported,
                format!("gamescope_control is version {version}, need {CONTROL_VERSION}; update SteamOS"),
            )
            .into());
        }
        let mut bind = name.to_ne_bytes().to_vec();
        put_string(&mut bind, CONTROL_INTERFACE);
        bind.extend(CONTROL_VERSION.to_ne_bytes());
        bind.extend(CONTROL.to_ne_bytes());
        stream.send(REGISTRY, REGISTRY_BIND, &bind)?;
        stream.request()?;

        // A paused game presents nothing for as long as it likes.
        stream.socket.set_read_timeout(None)?;
        Ok(stream)
    }

    /// A second handle, for shutting the connection down from another thread.
    pub(crate) fn socket(&self) -> io::Result<UnixStream> {
        self.socket.try_clone()
    }

    /// Blocks until the app's next frame and returns its frame time in nanoseconds.
    pub(crate) fn next_frametime(&mut self) -> Result<u64> {
        loop {
            let event = self.receive()?;
            if (event.object, event.opcode) != (CONTROL, CONTROL_STATS) {
                continue;
            }
            let mut args = Args(&event.body);
            let app_id = args.uint()?;
            let low = args.uint()?;
            let high = args.uint()?;
            if app_id == self.app_id {
                // Ask again at once: frames shown before gamescope sees this are missed.
                self.request()?;
                return Ok(u64::from(high) << 32 | u64::from(low));
            }
        }
    }

    fn request(&mut self) -> io::Result<()> {
        self.send(CONTROL, CONTROL_REQUEST_STATS, &self.app_id.to_ne_bytes())
    }

    /// Reads the registry up to the sync reply. Returns the control global's name and version.
    fn find_control(&mut self) -> io::Result<(u32, u32)> {
        let mut found = None;
        loop {
            let event = self.receive()?;
            match (event.object, event.opcode) {
                (REGISTRY, REGISTRY_GLOBAL) => {
                    let mut args = Args(&event.body);
                    let name = args.uint()?;
                    if args.string()? == CONTROL_INTERFACE.as_bytes() {
                        found = Some((name, args.uint()?));
                    }
                }
                (CALLBACK, CALLBACK_DONE) => {
                    return found.ok_or_else(|| {
                        io::Error::new(
                            ErrorKind::Unsupported,
                            "this Wayland compositor is not gamescope",
                        )
                    });
                }
                _ => {}
            }
        }
    }

    fn send(&mut self, object: u32, opcode: u16, body: &[u8]) -> io::Result<()> {
        self.socket.write_all(&encode(object, opcode, body))
    }

    fn receive(&mut self) -> io::Result<Event> {
        let event = read_message(&mut self.socket).map_err(|err| match err.kind() {
            ErrorKind::UnexpectedEof => {
                io::Error::new(err.kind(), "gamescope closed the connection")
            }
            _ => err,
        })?;
        if (event.object, event.opcode) == (DISPLAY, DISPLAY_ERROR) {
            let mut args = Args(&event.body);
            let (_object, _code) = (args.uint()?, args.uint()?);
            let message = String::from_utf8_lossy(args.string()?).into_owned();
            return Err(io::Error::other(format!("gamescope error: {message}")));
        }
        Ok(event)
    }
}

struct Event {
    object: u32,
    opcode: u16,
    body: Vec<u8>,
}

/// Header: object id, then size (header included) in the high half and opcode in the low.
fn encode(object: u32, opcode: u16, body: &[u8]) -> Vec<u8> {
    let size = 8 + body.len() as u32;
    let mut message = object.to_ne_bytes().to_vec();
    message.extend((size << 16 | u32::from(opcode)).to_ne_bytes());
    message.extend(body);
    message
}

fn read_message(from: &mut impl Read) -> io::Result<Event> {
    let mut header = [0; 8];
    from.read_exact(&mut header)?;
    let mut args = Args(&header);
    let object = args.uint()?;
    let word = args.uint()?;
    let size = (word >> 16) as usize;
    let mut body = vec![0; size.checked_sub(header.len()).ok_or_else(malformed)?];
    from.read_exact(&mut body)?;
    Ok(Event {
        object,
        opcode: word as u16,
        body,
    })
}

/// Strings are length-prefixed, NUL-terminated and padded to four bytes.
fn put_string(body: &mut Vec<u8>, text: &str) {
    let len = text.len() + 1;
    body.extend((len as u32).to_ne_bytes());
    body.extend(text.as_bytes());
    body.resize(body.len() + len.next_multiple_of(4) - text.len(), 0);
}

/// Reads arguments off the front of a message body.
struct Args<'a>(&'a [u8]);

impl<'a> Args<'a> {
    fn uint(&mut self) -> io::Result<u32> {
        let (value, rest) = self.0.split_first_chunk().ok_or_else(malformed)?;
        self.0 = rest;
        Ok(u32::from_ne_bytes(*value))
    }

    fn string(&mut self) -> io::Result<&'a [u8]> {
        let len = self.uint()? as usize;
        let text = self.0.get(..len).ok_or_else(malformed)?;
        self.0 = self
            .0
            .get(len.next_multiple_of(4)..)
            .ok_or_else(malformed)?;
        Ok(text.strip_suffix(&[0]).unwrap_or(text))
    }
}

fn malformed() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "malformed Wayland message")
}

/// The compositor's side of the connection, for tests.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    pub(crate) struct Compositor(pub(crate) UnixStream);

    impl Compositor {
        fn event(&mut self, object: u32, opcode: u16, body: &[u8]) {
            self.0.write_all(&encode(object, opcode, body)).unwrap();
        }

        fn expect(&mut self, object: u32, opcode: u16) -> Vec<u8> {
            let message = read_message(&mut self.0).unwrap();
            assert_eq!((message.object, message.opcode), (object, opcode));
            message.body
        }

        /// Answers the registry request with these globals, named 1, 2, and so on.
        pub(crate) fn advertise(&mut self, globals: &[(&str, u32)]) {
            assert_eq!(self.expect(1, 1), 2u32.to_ne_bytes());
            assert_eq!(self.expect(1, 0), 3u32.to_ne_bytes());
            for (name, (interface, version)) in (1u32..).zip(globals) {
                let mut body = name.to_ne_bytes().to_vec();
                put_string(&mut body, interface);
                body.extend(version.to_ne_bytes());
                self.event(2, 0, &body);
            }
            self.event(3, 0, &0u32.to_ne_bytes());
        }

        /// Completes the handshake as a current gamescope, control being global 2.
        pub(crate) fn accept(&mut self) {
            self.advertise(&[("wl_compositor", 5), ("gamescope_control", 7)]);
            let bind = self.expect(2, 0);
            let mut args = Args(&bind);
            assert_eq!(args.uint().unwrap(), 2);
            assert_eq!(args.string().unwrap(), b"gamescope_control");
            assert_eq!(args.uint().unwrap(), 6);
            assert_eq!(args.uint().unwrap(), 4);
            // Bind is followed by a burst of feature_support events.
            self.event(4, 0, &[0; 12]);
        }

        pub(crate) fn expect_request(&mut self, app_id: u32) {
            assert_eq!(self.expect(4, 6), app_id.to_ne_bytes());
        }

        pub(crate) fn present(&mut self, app_id: u32, frametime_ns: u64) {
            let words = [app_id, frametime_ns as u32, (frametime_ns >> 32) as u32];
            self.event(4, 3, &words.map(u32::to_ne_bytes).concat());
        }

        pub(crate) fn protocol_error(&mut self, text: &str) {
            let mut body = [0; 8].to_vec();
            put_string(&mut body, text);
            self.event(1, 0, &body);
        }
    }
}

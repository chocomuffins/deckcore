use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::{Error, Result};

/// One presented frame. Integer nanoseconds, so long captures lose no precision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSample {
    /// When the frame was reported, on a monotonic clock that starts at zero when the
    /// source connects.
    pub timestamp_ns: u64,
    /// Time since the game's previous new frame reached the display.
    pub frametime_ns: u64,
}

impl FrameSample {
    pub fn frametime_ms(&self) -> f64 {
        self.frametime_ns as f64 / 1e6
    }
}

pub trait FrameSource {
    /// Returns the frames presented since the previous call.
    fn poll(&mut self) -> Result<Vec<FrameSample>>;
}

/// Follows one game's frames through gamescope. Needs Game Mode and a gamescope with
/// `gamescope_control` version 6. A background thread collects frames, so `poll` never
/// blocks and can be called as rarely as you like.
///
/// Frames that reach the screen within one round trip to gamescope of each other can be
/// missed. A long frame never is, because the request is already waiting when it ends.
pub struct DeckFrameSource {
    frames: Receiver<Result<FrameSample>>,
    /// Held back so frames collected before it are returned first.
    failure: Option<Error>,
    #[cfg(unix)]
    socket: std::os::unix::net::UnixStream,
}

impl DeckFrameSource {
    /// Follows the game with this Steam app id in the current session.
    pub fn connect(app_id: u32) -> Result<Self> {
        #[cfg(unix)]
        return Self::connect_to(&crate::gamescope::default_socket(), app_id);
        #[cfg(not(unix))]
        return Self::connect_to(Path::new(""), app_id);
    }

    /// Like [`connect`](Self::connect), with an explicit gamescope socket path.
    #[cfg(unix)]
    pub fn connect_to(socket: &Path, app_id: u32) -> Result<Self> {
        Self::start(std::os::unix::net::UnixStream::connect(socket)?, app_id)
    }

    /// Like [`connect`](Self::connect), with an explicit gamescope socket path.
    #[cfg(not(unix))]
    pub fn connect_to(_socket: &Path, _app_id: u32) -> Result<Self> {
        Err(io::Error::new(ErrorKind::Unsupported, "gamescope only runs on Linux").into())
    }

    #[cfg(unix)]
    fn start(socket: std::os::unix::net::UnixStream, app_id: u32) -> Result<Self> {
        let start = std::time::Instant::now();
        let mut stream = crate::gamescope::FrameStream::start(socket, app_id)?;
        let socket = stream.socket()?;
        let (sender, frames) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("deckcore-frames".into())
            .spawn(move || loop {
                let sample = stream.next_frametime().map(|frametime_ns| FrameSample {
                    timestamp_ns: start.elapsed().as_nanos() as u64,
                    frametime_ns,
                });
                let failed = sample.is_err();
                if sender.send(sample).is_err() || failed {
                    return;
                }
            })?;
        Ok(Self {
            frames,
            failure: None,
            socket,
        })
    }
}

impl FrameSource for DeckFrameSource {
    /// Once the connection is lost, returns any remaining frames, then an error on every
    /// later call.
    fn poll(&mut self) -> Result<Vec<FrameSample>> {
        if let Some(err) = self.failure.take() {
            return Err(err);
        }
        let mut samples = Vec::new();
        loop {
            match self.frames.try_recv() {
                Ok(Ok(sample)) => samples.push(sample),
                Ok(Err(err)) if samples.is_empty() => return Err(err),
                Ok(Err(err)) => {
                    self.failure = Some(err);
                    return Ok(samples);
                }
                Err(TryRecvError::Empty) => return Ok(samples),
                Err(TryRecvError::Disconnected) => {
                    return Err(io::Error::new(
                        ErrorKind::NotConnected,
                        "gamescope connection is closed",
                    )
                    .into())
                }
            }
        }
    }
}

#[cfg(unix)]
impl Drop for DeckFrameSource {
    fn drop(&mut self) {
        // Wakes the thread, which then exits.
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_ns_to_ms() {
        let sample = FrameSample {
            timestamp_ns: 0,
            frametime_ns: 16_666_667,
        };
        assert!((sample.frametime_ms() - 16.666_667).abs() < 1e-9);
    }
}

#[cfg(all(test, unix))]
mod capture_tests {
    use super::*;
    use crate::gamescope::fake::Compositor;
    use std::os::unix::net::UnixStream;
    use std::thread;
    use std::time::{Duration, Instant};

    const GAME: u32 = 620;

    /// Runs `script` as the compositor while a source connects to it.
    fn connect<T: Send + 'static>(
        script: impl FnOnce(&mut Compositor) -> T + Send + 'static,
    ) -> (Result<DeckFrameSource>, Compositor) {
        let (client, server) = UnixStream::pair().unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let server = thread::spawn(move || {
            let mut compositor = Compositor(server);
            script(&mut compositor);
            compositor
        });
        let source = DeckFrameSource::start(client, GAME);
        (source, server.join().unwrap())
    }

    /// Polls until `count` frames have arrived.
    fn collect(source: &mut DeckFrameSource, count: usize) -> Vec<FrameSample> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut samples = Vec::new();
        while samples.len() < count {
            assert!(Instant::now() < deadline, "timed out with {samples:?}");
            samples.extend(source.poll().unwrap());
            thread::sleep(Duration::from_millis(1));
        }
        samples
    }

    /// Polls until the source fails.
    fn wait_for_error(source: &mut DeckFrameSource) -> Error {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            assert!(Instant::now() < deadline, "timed out");
            if let Err(err) = source.poll() {
                return err;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn is_unsupported(result: Result<DeckFrameSource>) -> bool {
        matches!(result, Err(Error::Io(err)) if err.kind() == ErrorKind::Unsupported)
    }

    #[test]
    fn follows_every_frame_of_the_game() {
        let (source, mut compositor) = connect(|c| {
            c.accept();
            c.expect_request(GAME);
        });
        let mut source = source.unwrap();
        assert_eq!(source.poll().unwrap(), []);

        // The last one needs both halves of the 64-bit value.
        let frametimes = [16_666_667, 50_000_000, 5_000_000_000];
        for frametime in frametimes {
            compositor.present(GAME + 1, 1);
            compositor.present(GAME, frametime);
            compositor.expect_request(GAME);
        }
        let samples = collect(&mut source, frametimes.len());
        assert!(samples.iter().map(|s| s.frametime_ns).eq(frametimes));
        assert!(samples.is_sorted_by_key(|s| s.timestamp_ns));
    }

    #[test]
    fn rejects_old_gamescope_and_other_compositors() {
        let (old, _) = connect(|c| c.advertise(&[("gamescope_control", 5)]));
        assert!(is_unsupported(old));
        let (other, _) = connect(|c| c.advertise(&[("wl_compositor", 5)]));
        assert!(is_unsupported(other));
    }

    #[test]
    fn reports_a_lost_connection() {
        let (source, mut compositor) = connect(|c| c.accept());
        let mut source = source.unwrap();
        compositor.present(GAME, 7);
        compositor.protocol_error("bad request");
        assert_eq!(collect(&mut source, 1)[0].frametime_ns, 7);
        let err = wait_for_error(&mut source);
        assert!(err.to_string().contains("bad request"), "{err}");
        // Still an error afterwards, not an empty success.
        wait_for_error(&mut source);
        assert!(source.poll().is_err());
    }

    #[test]
    fn dropping_the_source_closes_the_connection() {
        let (source, mut compositor) = connect(|c| {
            c.accept();
            c.expect_request(GAME);
        });
        drop(source.unwrap());
        assert_eq!(io::Read::read(&mut compositor.0, &mut [0; 1]).unwrap(), 0);
    }
}

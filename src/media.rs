//! Now playing: shows what Spotify (or any other music app) is playing and lets the menus play,
//! pause and skip it.
//!
//! No Spotify account linking is needed. On Windows the game reads the system media controls,
//! the same ones behind the volume pop-up and the keyboard's media keys, which the Spotify
//! desktop app reports to. On Linux it asks `playerctl` (MPRIS). Anywhere else, or with no music
//! app open, there is simply nothing playing.
//!
//! All the talking to the system happens on a background thread, so a slow answer can never hold
//! up a frame.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// the app is Spotify (rather than a browser or another player)
    pub spotify: bool,
    /// seconds into the track, and its length (0 when the app does not say)
    pub pos: f32,
    pub len: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Toggle,
    Next,
    Prev,
}

pub struct Media {
    now: Arc<Mutex<Option<(Track, Instant)>>>,
    tx: Sender<Cmd>,
}

impl Media {
    pub fn start() -> Self {
        let now = Arc::new(Mutex::new(None));
        let (tx, rx) = mpsc::channel::<Cmd>();
        let shared = now.clone();
        let _ = std::thread::Builder::new().name("media".into()).spawn(move || {
            let mut sys = sys::Sys::new();
            loop {
                let t = sys.poll();
                *shared.lock().unwrap() = t.map(|t| (t, Instant::now()));
                match rx.recv_timeout(Duration::from_millis(1000)) {
                    Ok(c) => {
                        sys.command(c);
                        // give the player a moment to act before asking again
                        std::thread::sleep(Duration::from_millis(150));
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Media { now, tx }
    }

    /// What is playing right now, with the position moved on since it was last read.
    pub fn now(&self) -> Option<Track> {
        let g = self.now.lock().ok()?;
        let (t, at) = g.as_ref()?;
        let mut t = t.clone();
        if t.playing && t.len > 0.0 {
            t.pos = (t.pos + at.elapsed().as_secs_f32()).min(t.len);
        }
        Some(t)
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
}

#[cfg(windows)]
mod sys {
    use super::{Cmd, Track};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    use windows::Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status};

    pub struct Sys {
        mgr: Option<Manager>,
        tried: Option<Instant>,
    }

    impl Sys {
        pub fn new() -> Self {
            Sys { mgr: None, tried: None }
        }

        fn manager(&mut self) -> Option<&Manager> {
            if self.mgr.is_none() && self.tried.is_none_or(|t| t.elapsed().as_secs() >= 10) {
                self.tried = Some(Instant::now());
                self.mgr = Manager::RequestAsync().and_then(|op| op.join()).ok();
            }
            self.mgr.as_ref()
        }

        /// Spotify if it is open, otherwise whichever app Windows thinks is current.
        fn session(&mut self) -> Option<(Session, bool)> {
            let m = self.manager()?;
            if let Ok(list) = m.GetSessions() {
                for i in 0..list.Size().unwrap_or(0) {
                    if let Ok(s) = list.GetAt(i) {
                        if s.SourceAppUserModelId().is_ok_and(|id| id.to_string().to_lowercase().contains("spotify")) {
                            return Some((s, true));
                        }
                    }
                }
            }
            m.GetCurrentSession().ok().map(|s| (s, false))
        }

        pub fn poll(&mut self) -> Option<Track> {
            let (s, spotify) = self.session()?;
            let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
            let title = props.Title().ok()?.to_string();
            if title.is_empty() {
                return None;
            }
            let artist = props.Artist().map(|a| a.to_string()).unwrap_or_default();
            let playing = s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()).is_ok_and(|st| st == Status::Playing);
            let (mut pos, mut len) = (0.0, 0.0);
            if let Ok(tl) = s.GetTimelineProperties() {
                len = tl.EndTime().map_or(0.0, |t| t.Duration as f64 / 1e7) as f32;
                pos = tl.Position().map_or(0.0, |t| t.Duration as f64 / 1e7) as f32;
                // the position is as of the last update: add the time since, while it plays
                if playing {
                    if let (Ok(at), Ok(now)) = (tl.LastUpdatedTime(), SystemTime::now().duration_since(UNIX_EPOCH)) {
                        let now_ticks = (now.as_secs_f64() + 11_644_473_600.0) * 1e7;
                        let since = ((now_ticks - at.UniversalTime as f64) / 1e7) as f32;
                        if (0.0..3600.0).contains(&since) {
                            pos += since;
                        }
                    }
                }
                pos = pos.clamp(0.0, len.max(0.0));
            }
            Some(Track { title, artist, playing, spotify, pos, len })
        }

        pub fn command(&mut self, c: Cmd) {
            let Some((s, _)) = self.session() else { return };
            let op = match c {
                Cmd::Toggle => s.TryTogglePlayPauseAsync(),
                Cmd::Next => s.TrySkipNextAsync(),
                Cmd::Prev => s.TrySkipPreviousAsync(),
            };
            let _ = op.and_then(|o| o.join());
        }
    }
}

#[cfg(target_os = "linux")]
mod sys {
    use super::{Cmd, Track};
    use std::process::{Command, Stdio};

    /// Talks to MPRIS players through `playerctl`, Spotify first. Gives up quietly if it is missing.
    pub struct Sys {
        missing: bool,
    }

    const PLAYERS: &str = "spotify,%any";

    impl Sys {
        pub fn new() -> Self {
            Sys { missing: false }
        }

        pub fn poll(&mut self) -> Option<Track> {
            if self.missing {
                return None;
            }
            let out = match Command::new("playerctl").args(["-p", PLAYERS, "metadata", "--format", "{{status}}\t{{playerName}}\t{{title}}\t{{artist}}\t{{position}}\t{{mpris:length}}"]).stderr(Stdio::null()).output() {
                Ok(o) => o,
                Err(_) => {
                    self.missing = true;
                    return None;
                }
            };
            let text = String::from_utf8_lossy(&out.stdout);
            let f: Vec<&str> = text.trim_end().split('\t').collect();
            if f.len() < 6 || f[2].is_empty() {
                return None;
            }
            let us = |s: &str| s.parse::<f64>().map_or(0.0, |v| (v / 1e6) as f32);
            Some(Track { playing: f[0] == "Playing", spotify: f[1].eq_ignore_ascii_case("spotify"), title: f[2].into(), artist: f[3].into(), pos: us(f[4]), len: us(f[5]) })
        }

        pub fn command(&mut self, c: Cmd) {
            if self.missing {
                return;
            }
            let verb = match c {
                Cmd::Toggle => "play-pause",
                Cmd::Next => "next",
                Cmd::Prev => "previous",
            };
            let _ = Command::new("playerctl").args(["-p", PLAYERS, verb]).stderr(Stdio::null()).status();
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod sys {
    use super::{Cmd, Track};
    pub struct Sys;
    impl Sys {
        pub fn new() -> Self {
            Sys
        }
        pub fn poll(&mut self) -> Option<Track> {
            None
        }
        pub fn command(&mut self, _c: Cmd) {}
    }
}

//! Tells Windows what the built-in YouTube Music player plays, so the keyboard's media keys and the
//! volume flyout control it, and other programs can show how far the song is.
use crate::media::Command;
use std::time::{Duration, Instant};
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::*;
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{HSTRING, Ref, Result, factory};

pub struct Keys {
    controls: SystemMediaTransportControls,
    /// Title, artist and whether it plays, as last told to Windows.
    told: Option<(String, String, bool)>,
    line: Option<Line>,
}

/// The message code for a jump within the song. Its second parameter is the place in milliseconds.
pub const SEEK: usize = 5;

/// The song's place and length in seconds, as last told to Windows.
#[derive(Clone, Copy)]
struct Line {
    position: f32,
    length: f32,
    playing: bool,
    at: Instant,
}

impl Line {
    /// Whether Windows, which counts on by itself while a song plays, needs to hear the place again.
    fn outdated(&self, now: &Line) -> bool {
        let passed = now.at.duration_since(self.at);
        let expected = self.position + if self.playing { passed.as_secs_f32() } else { 0.0 };
        self.playing != now.playing
            || (self.length - now.length).abs() > 0.05
            || (expected - now.position).abs() > 0.75
            // Some programs only show the place they were last told.
            || now.playing && passed >= Duration::from_secs(4)
    }
}

fn span(seconds: f32) -> TimeSpan {
    TimeSpan { Duration: (seconds.max(0.0) as f64 * 1e7) as i64 }
}

/// What a message from `Keys` asks for. `None` for a message that means nothing.
pub fn command(code: usize, playing: bool) -> Option<Command> {
    match code {
        // Play and pause say what they want, a toggle does not.
        1 if !playing => Some(Command::Toggle),
        2 if playing => Some(Command::Toggle),
        3 => Some(Command::Next),
        4 => Some(Command::Previous),
        _ => None,
    }
}

impl Keys {
    /// Buttons arrive at `hwnd` as `message`, with the code for `command` in its first parameter.
    pub fn new(hwnd: HWND, message: u32) -> Result<Keys> {
        let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd)? };
        controls.SetIsEnabled(false)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;
        let to = hwnd.0 as isize;
        controls.ButtonPressed(&TypedEventHandler::new(
            move |_, args: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
                let code = match args.ok()?.Button()? {
                    SystemMediaTransportControlsButton::Play => 1,
                    SystemMediaTransportControlsButton::Pause => 2,
                    SystemMediaTransportControlsButton::Next => 3,
                    SystemMediaTransportControlsButton::Previous => 4,
                    _ => return Ok(()),
                };
                unsafe { PostMessageW(Some(HWND(to as *mut _)), message, WPARAM(code), LPARAM(0)) }
            },
        ))?;
        controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(
            move |_, args: Ref<PlaybackPositionChangeRequestedEventArgs>| {
                let to_ms = args.ok()?.RequestedPlaybackPosition()?.Duration.max(0) / 10_000;
                unsafe { PostMessageW(Some(HWND(to as *mut _)), message, WPARAM(SEEK), LPARAM(to_ms as isize)) }
            },
        ))?;
        Ok(Keys { controls, told: None, line: None })
    }

    /// Passes on the place in the song, when Windows would otherwise have it wrong.
    pub fn tell_place(&mut self, position: f32, length: f32, playing: bool) -> Result<()> {
        if self.told.is_none() {
            return Ok(());
        }
        let now = Line { position, length, playing, at: Instant::now() };
        if self.line.is_some_and(|l| !l.outdated(&now)) {
            return Ok(());
        }
        let line = SystemMediaTransportControlsTimelineProperties::new()?;
        line.SetStartTime(span(0.0))?;
        line.SetMinSeekTime(span(0.0))?;
        line.SetPosition(span(position.min(length)))?;
        line.SetMaxSeekTime(span(length))?;
        line.SetEndTime(span(length))?;
        self.controls.UpdateTimelineProperties(&line)?;
        self.line = Some(now);
        Ok(())
    }

    /// Passes on the song, but only when something changed. `None` takes NightRust off the list.
    pub fn tell(&mut self, song: Option<(&str, &str, &str)>, playing: bool) -> Result<()> {
        let now = song.map(|(title, artist, _)| (title.to_string(), artist.to_string(), playing));
        if now == self.told {
            return Ok(());
        }
        let Some((title, artist, art)) = song else {
            (self.told, self.line) = (None, None);
            return self.controls.SetIsEnabled(false);
        };
        let same = self.told.as_ref().is_some_and(|t| t.0 == title && t.1 == artist);
        self.told = now;
        self.controls.SetIsEnabled(true)?;
        self.controls.SetPlaybackStatus(if playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
        if same {
            return Ok(());
        }
        self.line = None;
        let shown = self.controls.DisplayUpdater()?;
        shown.ClearAll()?;
        shown.SetType(MediaPlaybackType::Music)?;
        shown.MusicProperties()?.SetTitle(&HSTRING::from(title))?;
        shown.MusicProperties()?.SetArtist(&HSTRING::from(artist))?;
        if let Ok(uri) = Uri::CreateUri(&HSTRING::from(art)) {
            shown.SetThumbnail(&RandomAccessStreamReference::CreateFromUri(&uri)?)?;
        }
        shown.Update()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_is_told_only_when_windows_would_be_wrong() {
        let at = Instant::now();
        let after = |s: f32| at + Duration::from_secs_f32(s);
        let told = Line { position: 10.0, length: 200.0, playing: true, at };
        assert!(!told.outdated(&Line { position: 12.0, at: after(2.0), ..told }));
        assert!(told.outdated(&Line { position: 90.0, at: after(2.0), ..told }), "a jump");
        assert!(told.outdated(&Line { position: 12.0, playing: false, at: after(2.0), ..told }), "a pause");
        assert!(told.outdated(&Line { position: 12.0, length: 180.0, at: after(2.0), ..told }), "a new length");
        assert!(told.outdated(&Line { position: 14.5, at: after(4.5), ..told }), "a while");
        let paused = Line { playing: false, ..told };
        assert!(!paused.outdated(&Line { at: after(60.0), ..paused }));
        assert!(paused.outdated(&Line { position: 50.0, at: after(60.0), ..paused }), "a jump while paused");
    }

    /// Needs a desktop, so it runs only when asked: cargo test windows_shows -- --ignored
    #[test]
    #[ignore]
    fn windows_shows_the_place_and_can_change_it() {
        use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::w;
        const MESSAGE: u32 = WM_APP + 3;
        crate::media::com_init();
        let hwnd = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("place test"), WS_POPUP, 0, 0, 10, 10, None, None, None, None)
        }
        .unwrap();
        let pump = |time: f32| {
            let (end, mut jump) = (Instant::now() + Duration::from_secs_f32(time), None);
            while Instant::now() < end {
                let mut m = MSG::default();
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    if m.message == MESSAGE && m.wParam.0 == SEEK {
                        jump = Some(m.lParam.0);
                    }
                    unsafe { DispatchMessageW(&m) };
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            jump
        };
        let mut keys = Keys::new(hwnd, MESSAGE).unwrap();
        keys.tell(Some(("Place test", "Nobody", "")), true).unwrap();
        keys.tell_place(42.0, 200.0, true).unwrap();
        pump(1.5);
        let manager = Manager::RequestAsync().unwrap().join().unwrap();
        let find = || {
            manager.GetSessions().unwrap().into_iter().find(|s| {
                s.TryGetMediaPropertiesAsync().and_then(|p| p.join()).and_then(|p| p.Title()).is_ok_and(|t| t == "Place test")
            })
        };
        let session = find().expect("Windows lists the song");
        let line = session.GetTimelineProperties().unwrap();
        assert_eq!(line.Position().unwrap().Duration, 420_000_000);
        assert_eq!(line.EndTime().unwrap().Duration, 2_000_000_000);
        assert!(line.LastUpdatedTime().unwrap().UniversalTime > 0);
        assert!(session.GetPlaybackInfo().unwrap().Controls().unwrap().IsPlaybackPositionEnabled().unwrap());
        let asked = session.TryChangePlaybackPositionAsync(900_000_000).unwrap();
        assert_eq!(pump(1.5), Some(90_000));
        assert!(asked.join().unwrap());
        keys.tell(None, false).unwrap();
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

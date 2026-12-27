//! Tells Windows what the built-in YouTube Music player plays, so the keyboard's media keys and the
//! volume flyout control it.
use crate::media::Command;
use windows::Foundation::{TypedEventHandler, Uri};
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
        Ok(Keys { controls, told: None })
    }

    /// Passes on the song, but only when something changed. `None` takes NightRust off the list.
    pub fn tell(&mut self, song: Option<(&str, &str, &str)>, playing: bool) -> Result<()> {
        let now = song.map(|(title, artist, _)| (title.to_string(), artist.to_string(), playing));
        if now == self.told {
            return Ok(());
        }
        let Some((title, artist, art)) = song else {
            self.told = None;
            return self.controls.SetIsEnabled(false);
        };
        let same = self.told.as_ref().is_some_and(|t| t.0 == title && t.1 == artist);
        self.told = now;
        self.controls.SetIsEnabled(true)?;
        self.controls.SetPlaybackStatus(if playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
        if same {
            return Ok(());
        }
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

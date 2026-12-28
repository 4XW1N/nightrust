//! Hears what the PC is playing, so the light along the edges can move with it.
//! The sound is measured as it passes and never kept.
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

/// Quieter than this counts as silence.
const FLOOR: f32 = 0.0004;

/// Finds the loudness and the bass beats in a stream of samples.
struct Bass {
    /// Samples in a hundredth of a second.
    block: usize,
    /// How far the filter follows each sample; lets through what is below about 150 Hz.
    follow: f32,
    low: [f32; 2],
    sums: (f32, f32),
    count: usize,
    /// The loudest lately, for all sound and for the bass, so quiet songs move the light as well.
    peaks: (f32, f32),
    level: f32,
    /// Usual strength of the bass.
    usual: f32,
    /// Blocks since the last beat.
    since: u32,
    beat: f32,
    heard: bool,
}
impl Bass {
    fn new(rate: f32) -> Bass {
        Bass {
            block: (rate / 100.0).max(1.0) as usize,
            follow: 1.0 - (-std::f32::consts::TAU * 150.0 / rate).exp(),
            low: [0.0; 2],
            sums: (0.0, 0.0),
            count: 0,
            peaks: (FLOOR, FLOOR),
            level: 0.0,
            usual: 0.0,
            since: 100,
            beat: 0.0,
            heard: false,
        }
    }

    fn hear(&mut self, x: f32) {
        let x = if x.is_finite() { x } else { 0.0 };
        self.low[0] += (x - self.low[0]) * self.follow;
        self.low[1] += (self.low[0] - self.low[1]) * self.follow;
        self.sums.0 += x * x;
        self.sums.1 += self.low[1] * self.low[1];
        self.count += 1;
        if self.count < self.block {
            return;
        }
        let n = self.count as f32;
        let (all, low) = ((self.sums.0 / n).sqrt(), (self.sums.1 / n).sqrt());
        (self.sums, self.count) = ((0.0, 0.0), 0);
        // Half of a peak is forgotten in about seven seconds.
        self.peaks = ((self.peaks.0 * 0.999).max(all).max(FLOOR), (self.peaks.1 * 0.999).max(low).max(FLOOR));
        self.level = (self.level * 0.94).max(all / self.peaks.0);
        self.heard |= all > FLOOR;
        self.since = self.since.saturating_add(1);
        let strength = low / self.peaks.1;
        if low > FLOOR && low > self.usual * 1.4 && strength > 0.4 && self.since > 20 {
            self.beat = self.beat.max(strength);
            self.since = 0;
        }
        self.usual += (low - self.usual) * 0.06;
    }
}

struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    bass: Bass,
}
impl Stream {
    fn open() -> Option<Stream> {
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let client: IAudioClient = all.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.Activate(CLSCTX_ALL, None).ok()?;
            let format = client.GetMixFormat().ok()?;
            let WAVEFORMATEX { nChannels: channels, nSamplesPerSec: rate, wBitsPerSample: bits, .. } = *format;
            // Windows mixes in 32-bit floats. A fifth of a second is kept between two frames.
            let ready = bits == 32
                && channels > 0
                && rate > 0
                && client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, format, None).is_ok();
            CoTaskMemFree(Some(format as *const _));
            if !ready {
                return None;
            }
            let capture: IAudioCaptureClient = client.GetService().ok()?;
            client.Start().ok()?;
            Some(Stream { client, capture, channels: channels as usize, bass: Bass::new(rate as f32) })
        }
    }

    /// Takes in everything played since the last call.
    fn read(&mut self) -> windows::core::Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    (0..frames).for_each(|_| self.bass.hear(0.0));
                } else {
                    let samples = std::slice::from_raw_parts(data as *const f32, frames as usize * self.channels);
                    for f in samples.chunks_exact(self.channels) {
                        self.bass.hear(f.iter().sum::<f32>() / self.channels as f32);
                    }
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

pub struct Ear {
    stream: Option<Stream>,
    tried: Option<Instant>,
    heard: Instant,
}
impl Ear {
    pub fn new() -> Ear {
        Ear { stream: None, tried: None, heard: Instant::now() }
    }

    /// Stops listening while there is nothing to light up.
    pub fn rest(&mut self) {
        (self.stream, self.tried) = (None, None);
    }

    /// Loudness, or nothing in silence, and the strength of a beat that just came, both 0..1.
    /// None if the sound can't be heard on this PC.
    pub fn read(&mut self) -> Option<(Option<f32>, f32)> {
        // A long silence may mean that the sound now goes to another device.
        let retry = self.tried.is_none_or(|t| t.elapsed() > Duration::from_secs(4));
        if retry && (self.stream.is_none() || self.heard.elapsed() > Duration::from_secs(4)) {
            self.stream = None;
            self.stream = Stream::open();
            self.tried = Some(Instant::now());
        }
        let s = self.stream.as_mut()?;
        if s.read().is_err() {
            self.stream = None;
            return None;
        }
        if std::mem::take(&mut s.bass.heard) {
            self.heard = Instant::now();
        }
        let beat = std::mem::take(&mut s.bass.beat);
        Some((Some(s.bass.level).filter(|_| self.heard.elapsed() < Duration::from_secs(1)), beat))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Beats found in ten seconds of a steady high tone with a bass drum twice a second.
    fn beats(volume: f32, drum: f32) -> Vec<f32> {
        let rate = 48000.0;
        let mut b = Bass::new(rate);
        let mut found = vec![];
        for n in 0..480_000 {
            let t = n as f32 / rate;
            let since = t % 0.5;
            let tone = (t * 1000.0 * std::f32::consts::TAU).sin() * 0.3;
            let hit = (since * 60.0 * std::f32::consts::TAU).sin() * (-since * 14.0).exp() * drum;
            b.hear((tone + hit) * volume);
            if std::mem::take(&mut b.beat) > 0.0 {
                found.push(t);
            }
        }
        found
    }

    #[test]
    fn bass_drums_are_found_at_any_volume() {
        for volume in [1.0, 0.05] {
            let all = beats(volume, 0.8);
            assert!((19..=21).contains(&all.len()), "{} beats at volume {volume}", all.len());
            // Each within 60 ms of the drum.
            assert!(all.iter().all(|t| t % 0.5 < 0.06), "{all:?}");
        }
        assert!(beats(1.0, 0.0).len() <= 1);
        assert!(beats(0.0, 0.8).is_empty());
    }

    /// Needs a song playing: cargo test --target-dir target/t hears_this_pc -- --ignored --nocapture
    #[test]
    #[ignore]
    fn hears_this_pc() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let mut ear = Ear::new();
        let (mut count, mut low, mut high) = (0, 1.0f32, 0.0f32);
        for _ in 0..625 {
            std::thread::sleep(Duration::from_millis(16));
            let (level, beat) = ear.read().expect("no loopback");
            count += (beat > 0.0) as u32;
            if let Some(l) = level {
                (low, high) = (low.min(l), high.max(l));
            }
        }
        println!("{count} beats in 10 s, loudness {low:.2} to {high:.2}");
        assert!(high > 0.0, "nothing is playing");
    }
}

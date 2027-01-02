use safer_ffi::prelude::*;

#[derive_ReprC]
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoomPlayerEventKind {
    Play,
    Pause,
    TogglePlayPause,
    NextTrack,
    PreviousTrack,
    Seek,
    Lost,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoomPlayerEvent {
    pub(super) kind: LoomPlayerEventKind,
    pub(super) connection: u32,
    pub(super) seconds: f64,
}

#[derive_ReprC]
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoomPlayerKind {
    Audio,
    Video,
}

#[derive_ReprC]
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoomPlayerState {
    Playing,
    Paused,
    Stopped,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomPlayerArtwork<'a> {
    pub(super) fresh: bool,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) pixels: c_slice::Ref<'a, u8>,
}

#[derive_ReprC]
#[repr(C)]
pub struct LoomPlayerItem<'a> {
    pub(super) title: c_slice::Ref<'a, u8>,
    pub(super) artist: c_slice::Ref<'a, u8>,
    pub(super) has_artist: bool,
    pub(super) kind: LoomPlayerKind,
    pub(super) state: LoomPlayerState,
    pub(super) duration: f64,
    pub(super) elapsed: f64,
    pub(super) rate: f64,
    pub(super) track_identity: c_slice::Ref<'a, u8>,
    pub(super) has_track_identity: bool,
    pub(super) artwork: LoomPlayerArtwork<'a>,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoomPlayerAvailable {
    pub(super) next: bool,
    pub(super) previous: bool,
    pub(super) seek: bool,
}

pub(super) const MAX_ARTWORK_SIDE: u32 = 4096;
pub(super) const MAX_ARTWORK_PIXELS: u64 = 4 * 1024 * 1024;
pub(super) type Artwork = (u32, u32, Vec<u8>);

impl LoomPlayerArtwork<'_> {
    fn read(&self) -> Option<Artwork> {
        let pixels = self.pixels.as_slice();
        let count = u64::from(self.width).checked_mul(u64::from(self.height))?;
        let bytes = usize::try_from(count.checked_mul(4)?).ok()?;
        if self.width == 0
            || self.height == 0
            || self.width > MAX_ARTWORK_SIDE
            || self.height > MAX_ARTWORK_SIDE
            || count > MAX_ARTWORK_PIXELS
            || pixels.len() != bytes
        {
            return None;
        }
        Some((self.width, self.height, pixels.to_vec()))
    }
}

impl LoomPlayerItem<'_> {
    pub(super) fn read(&self) -> (NowPlaying, Option<Option<Artwork>>) {
        let title = String::from_utf8_lossy(self.title.as_slice()).into_owned();
        let artist = self.has_artist.then(|| String::from_utf8_lossy(self.artist.as_slice()).into_owned());
        let track_identity = self.has_track_identity.then(|| self.track_identity.as_slice().to_vec());
        let artwork = self.artwork.fresh.then(|| self.artwork.read());
        (NowPlaying::new(title, artist, self.kind, self.state, self.duration, self.elapsed, self.rate, track_identity, 0), artwork)
    }
}

pub(super) fn strip_nul(text: &str) -> String {
    text.chars().filter(|&c| c != '\0').collect()
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct NowPlaying {
    pub(super) title: String,
    pub(super) artist: Option<String>,
    pub(super) kind: LoomPlayerKind,
    pub(super) state: LoomPlayerState,
    pub(super) duration: f64,
    pub(super) elapsed: f64,
    pub(super) rate: f64,
    pub(super) track_identity: Option<Vec<u8>>,
    pub(super) artwork_version: u64,
}

impl NowPlaying {
    pub(super) fn new(
        title: String,
        artist: Option<String>,
        kind: LoomPlayerKind,
        state: LoomPlayerState,
        duration: f64,
        elapsed: f64,
        rate: f64,
        track_identity: Option<Vec<u8>>,
        artwork_version: u64,
    ) -> Self {
        let duration = if duration.is_finite() { duration.max(0.0) } else { 0.0 };
        let elapsed = if elapsed.is_finite() { elapsed.max(0.0).min(duration) } else { 0.0 };
        let rate = if rate.is_finite() { rate.max(0.0) } else { 0.0 };
        Self { title, artist, kind, state, duration, elapsed, rate, track_identity, artwork_version }
    }

    pub(super) fn current_position(&self, published_at: f64, now: f64) -> f64 {
        if self.state == LoomPlayerState::Playing {
            let next = self.elapsed + (now - published_at).max(0.0) * self.rate;
            if next.is_finite() { next.max(0.0).min(self.duration) } else { 0.0 }
        } else {
            self.elapsed
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn is_new_track(&self, previous: Option<&Self>) -> bool {
        let Some(previous) = previous else { return true };
        if previous.track_identity.is_some() || self.track_identity.is_some() {
            previous.track_identity != self.track_identity
        } else {
            previous.title != self.title || previous.artist != self.artist || previous.kind != self.kind
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Position {
    pub(super) value: f64,
    pub(super) at: f64,
    pub(super) advance: f64,
    pub(super) limit: Option<f64>,
}

impl Position {
    fn expected(self, time: f64) -> f64 {
        let next = self.value + (time - self.at).max(0.0) * self.advance;
        self.limit.map_or(next, |limit| next.min(limit))
    }

    pub(super) fn jumped(self, next: f64, time: f64, is_playing: bool) -> bool {
        (next - self.expected(time)).abs() > if is_playing { 0.5 } else { 0.01 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item<'a>(fresh: bool, width: u32, height: u32, pixels: &'a [u8]) -> LoomPlayerItem<'a> {
        LoomPlayerItem {
            title: b"Song".as_slice().into(),
            artist: b"Artist".as_slice().into(),
            has_artist: true,
            kind: LoomPlayerKind::Audio,
            state: LoomPlayerState::Playing,
            duration: 180.0,
            elapsed: 12.0,
            rate: 1.0,
            track_identity: b"".as_slice().into(),
            has_track_identity: false,
            artwork: LoomPlayerArtwork { fresh, width, height, pixels: pixels.into() },
        }
    }

    fn expected_metadata() -> NowPlaying {
        NowPlaying::new("Song".into(), Some("Artist".into()), LoomPlayerKind::Audio, LoomPlayerState::Playing, 180.0, 12.0, 1.0, None, 0)
    }

    #[test]
    fn artwork_accepts_valid_rgba_and_boundary_sizes() {
        let one = [10, 20, 30, 255];
        assert_eq!(item(true, 1, 1, &one).read(), (expected_metadata(), Some(Some((1, 1, one.to_vec())))));
        assert_eq!(item(false, 4097, 4097, &one).read(), (expected_metadata(), None));

        let wide = vec![7u8; 4096 * 4];
        let (meta, cover) = item(true, 4096, 1, &wide).read();
        assert_eq!(meta, expected_metadata());
        assert_eq!(cover, Some(Some((4096, 1, wide.clone()))));

        let (meta, cover) = item(true, 1, 4096, &wide).read();
        assert_eq!(meta, expected_metadata());
        assert_eq!(cover, Some(Some((1, 4096, wide))));

        let max_budget = vec![3u8; (MAX_ARTWORK_PIXELS as usize) * 4];
        let (meta, cover) = item(true, 4096, 1024, &max_budget).read();
        assert_eq!(meta, expected_metadata());
        assert_eq!(cover.as_ref().and_then(|c| c.as_ref()).map(|(w, h, p)| (*w, *h, p.len())), Some((4096, 1024, max_budget.len())));

        let (meta, cover) = item(true, 2048, 2048, &max_budget).read();
        assert_eq!(meta, expected_metadata());
        assert_eq!(cover.as_ref().and_then(|c| c.as_ref()).map(|(w, h, p)| (*w, *h, p.len())), Some((2048, 2048, max_budget.len())));
    }

    #[test]
    fn artwork_rejects_zero_oversized_overflowing_and_mismatched_bytes_while_keeping_metadata() {
        let cases = [
            (0, 1, 0),
            (1, 0, 0),
            (0, 0, 0),
            (4097, 1, 4097 * 4),
            (1, 4097, 4097 * 4),
            (1985, 2113, 1985 * 2113 * 4),
            (4096, 1025, 4096 * 1025 * 4),
            (2049, 2048, 2049 * 2048 * 4),
            (u32::MAX, u32::MAX, 4),
            (u32::MAX, 2, 8),
            (1, 1, 0),
            (1, 1, 3),
            (1, 1, 5),
            (2, 1, 4),
        ];
        for (width, height, len) in cases {
            let pixels = vec![0u8; len];
            let (meta, cover) = item(true, width, height, &pixels).read();
            assert_eq!(meta, expected_metadata(), "{width}x{height} ({len} bytes)");
            assert_eq!(cover, Some(None), "{width}x{height} ({len} bytes)");
        }
    }
}

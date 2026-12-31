use rodio::source::SeekError;
use rodio::Source;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

pub const SIMPLE_FREQS: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
pub const DEFAULT_GRAPHIC_Q: f32 = 1.41;
pub const MAX_PARAMETRIC_BANDS: usize = 16;
const POLL_FRAMES_INTERVAL: u32 = 256;
const BYPASS_EPS: f64 = 1e-5;
const RAMP_TIME_SEC: f64 = 0.015; // ~15ms smooth parameter interpolation

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EqMode {
    Simple,
    Parametric,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EqFilterType {
    LowShelf,
    Peaking,
    HighShelf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EqBand {
    pub id: String,
    pub enabled: bool,
    pub filter_type: EqFilterType,
    pub freq: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EqState {
    pub enabled: bool,
    pub mode: EqMode,
    pub preamp_db: f32,
    pub auto_preamp: bool,
    pub active_preset: Option<String>,
    pub bands: Vec<EqBand>,
}

impl Default for EqState {
    fn default() -> Self {
        Self::default_flat()
    }
}

impl EqState {
    pub fn default_flat() -> Self {
        let bands = SIMPLE_FREQS
            .iter()
            .enumerate()
            .map(|(i, &freq)| EqBand {
                id: format!("b{}", i + 1),
                enabled: true,
                filter_type: EqFilterType::Peaking,
                freq,
                gain_db: 0.0,
                q: DEFAULT_GRAPHIC_Q,
            })
            .collect();

        Self {
            enabled: false,
            mode: EqMode::Simple,
            preamp_db: 0.0,
            auto_preamp: true,
            active_preset: Some("flat".to_string()),
            bands,
        }
    }

    pub fn sanitized(mut self) -> Self {
        if !self.preamp_db.is_finite() {
            self.preamp_db = 0.0;
        }
        self.preamp_db = self.preamp_db.clamp(-12.0, 6.0);

        if self.bands.len() > MAX_PARAMETRIC_BANDS {
            self.bands.truncate(MAX_PARAMETRIC_BANDS);
        }

        for (i, band) in self.bands.iter_mut().enumerate() {
            if band.id.trim().is_empty() {
                band.id = format!("b{}", i + 1);
            }
            if !band.freq.is_finite() {
                band.freq = 1000.0;
            }
            band.freq = band.freq.clamp(20.0, 20000.0);

            if !band.gain_db.is_finite() {
                band.gain_db = 0.0;
            }
            band.gain_db = band.gain_db.clamp(-12.0, 12.0);

            if !band.q.is_finite() {
                band.q = DEFAULT_GRAPHIC_Q;
            }
            band.q = band.q.clamp(0.3, 10.0);
        }

        if self.bands.is_empty() {
            self.bands = Self::default_flat().bands;
        }

        self
    }

    pub fn effective_preamp_db(&self) -> f32 {
        if self.auto_preamp {
            let max_boost = self
                .bands
                .iter()
                .filter(|b| b.enabled)
                .map(|b| b.gain_db.max(0.0))
                .fold(0.0f32, f32::max);
            (-max_boost).clamp(-18.0, 0.0)
        } else {
            self.preamp_db.clamp(-12.0, 6.0)
        }
    }
}

pub struct EqShared {
    version: AtomicU64,
    state: RwLock<EqState>,
}

impl EqShared {
    pub fn new(initial: EqState) -> Self {
        Self {
            version: AtomicU64::new(1),
            state: RwLock::new(initial.sanitized()),
        }
    }

    pub fn get(&self) -> EqState {
        self.state.read().expect("eq lock poisoned").clone()
    }

    /// Non-blocking read for the real-time audio callback thread.
    /// Returns `None` if a UI write lock is currently held so audio never stalls.
    pub fn try_get(&self) -> Option<EqState> {
        self.state.try_read().ok().map(|guard| guard.clone())
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub fn set(&self, next: EqState) -> EqState {
        let clean = next.sanitized();
        {
            let mut guard = self.state.write().expect("eq lock poisoned");
            *guard = clean.clone();
        }
        self.version.fetch_add(1, Ordering::Release);
        clean
    }

    pub fn reset(&self) -> EqState {
        let mut flat = EqState::default_flat();
        {
            let mut guard = self.state.write().expect("eq lock poisoned");
            flat.enabled = guard.enabled;
            *guard = flat.clone();
        }
        self.version.fetch_add(1, Ordering::Release);
        flat
    }
}

#[derive(Debug, Clone, Copy)]
struct BiquadCoeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl BiquadCoeffs {
    const IDENTITY: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    #[inline]
    fn lerp_towards(&mut self, target: &Self, alpha: f64) {
        self.b0 += (target.b0 - self.b0) * alpha;
        self.b1 += (target.b1 - self.b1) * alpha;
        self.b2 += (target.b2 - self.b2) * alpha;
        self.a1 += (target.a1 - self.a1) * alpha;
        self.a2 += (target.a2 - self.a2) * alpha;
    }

    #[inline]
    fn max_diff(&self, other: &Self) -> f64 {
        (self.b0 - other.b0)
            .abs()
            .max((self.b1 - other.b1).abs())
            .max((self.b2 - other.b2).abs())
            .max((self.a1 - other.a1).abs())
            .max((self.a2 - other.a2).abs())
    }
}

fn compute_biquad(
    filter_type: EqFilterType,
    sample_rate: f64,
    freq: f64,
    gain_db: f64,
    q: f64,
) -> BiquadCoeffs {
    if !sample_rate.is_finite() || sample_rate <= 0.0 || gain_db.abs() < 0.01 {
        return BiquadCoeffs::IDENTITY;
    }

    let safe_freq = freq.clamp(20.0, (sample_rate * 0.45).max(20.0));
    let safe_q = q.clamp(0.3, 10.0);
    let a = 10.0f64.powf(gain_db / 40.0);
    let w0 = 2.0 * PI * safe_freq / sample_rate;
    let cos_w0 = w0.cos();
    let sin_w0 = w0.sin();
    let alpha = sin_w0 / (2.0 * safe_q);

    let (b0, b1, b2, a0, a1, a2) = match filter_type {
        EqFilterType::Peaking => (
            1.0 + alpha * a,
            -2.0 * cos_w0,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos_w0,
            1.0 - alpha / a,
        ),
        EqFilterType::LowShelf => {
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
            )
        }
        EqFilterType::HighShelf => {
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
            )
        }
    };

    if !a0.is_finite() || a0.abs() < 1e-12 {
        return BiquadCoeffs::IDENTITY;
    }

    let inv_a0 = 1.0 / a0;
    BiquadCoeffs {
        b0: b0 * inv_a0,
        b1: b1 * inv_a0,
        b2: b2 * inv_a0,
        a1: a1 * inv_a0,
        a2: a2 * inv_a0,
    }
}

#[inline]
fn db_to_linear(db: f64) -> f64 {
    10.0f64.powf(db / 20.0)
}

/// Transparent linear region up to 0.95, smooth `tanh` soft-knee limiting above 0.95,
/// with final hard clamp to `[-1.0, 1.0]`.
#[inline]
fn soft_limit(x: f64) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    const THRESH: f64 = 0.95;
    const HEADROOM: f64 = 1.0 - THRESH;
    let abs_x = x.abs();
    let out = if abs_x <= THRESH {
        x
    } else {
        let compressed = THRESH + HEADROOM * ((abs_x - THRESH) / HEADROOM).tanh();
        compressed.copysign(x)
    };
    out.clamp(-1.0, 1.0) as f32
}

struct BandFilter {
    id: String,
    active: bool,
    current: BiquadCoeffs,
    target: BiquadCoeffs,
    z1: Vec<f64>,
    z2: Vec<f64>,
}

impl BandFilter {
    fn new(id: String, target: BiquadCoeffs, channels: usize, start_identity: bool) -> Self {
        let current = if start_identity {
            BiquadCoeffs::IDENTITY
        } else {
            target
        };
        Self {
            id,
            active: true,
            current,
            target,
            z1: vec![0.0; channels],
            z2: vec![0.0; channels],
        }
    }

    #[inline]
    fn process_sample(&mut self, sample: f64, ch: usize) -> f64 {
        let z1 = self.z1[ch];
        let z2 = self.z2[ch];
        let out = self.current.b0 * sample + z1;
        let mut new_z1 = self.current.b1 * sample - self.current.a1 * out + z2;
        let mut new_z2 = self.current.b2 * sample - self.current.a2 * out;
        if new_z1.abs() < 1e-18 {
            new_z1 = 0.0;
        }
        if new_z2.abs() < 1e-18 {
            new_z2 = 0.0;
        }
        self.z1[ch] = new_z1;
        self.z2[ch] = new_z2;
        out
    }

    fn reset_state(&mut self) {
        self.z1.fill(0.0);
        self.z2.fill(0.0);
    }
}

pub struct EqualizerSource<S> {
    inner: S,
    shared: Arc<EqShared>,
    applied_version: u64,
    channels: usize,
    sample_rate: u32,
    channel_cursor: usize,
    frames_since_poll: u32,
    smooth_alpha: f64,
    target_enabled: bool,
    mix: f64,
    target_preamp: f64,
    current_preamp: f64,
    is_smoothing: bool,
    filters: Vec<BandFilter>,
}

impl<S> EqualizerSource<S>
where
    S: Source<Item = i16>,
{
    pub fn new(inner: S, shared: Arc<EqShared>) -> Self {
        let channels = (inner.channels() as usize).max(1);
        let sample_rate = inner.sample_rate().max(1);
        let smooth_alpha = 1.0 - (-1.0 / (RAMP_TIME_SEC * sample_rate as f64)).exp();

        let initial = shared.get();
        let version = shared.version();
        let target_preamp = db_to_linear(initial.effective_preamp_db() as f64);
        let filters = initial
            .bands
            .iter()
            .filter(|b| b.enabled)
            .map(|b| {
                let target = compute_biquad(
                    b.filter_type,
                    sample_rate as f64,
                    b.freq as f64,
                    b.gain_db as f64,
                    b.q as f64,
                );
                BandFilter::new(b.id.clone(), target, channels, false)
            })
            .collect();

        let mix = if initial.enabled { 1.0 } else { 0.0 };

        Self {
            inner,
            shared,
            applied_version: version,
            channels,
            sample_rate,
            channel_cursor: 0,
            frames_since_poll: 0,
            smooth_alpha,
            target_enabled: initial.enabled,
            mix,
            target_preamp,
            current_preamp: target_preamp,
            is_smoothing: false,
            filters,
        }
    }

    fn refresh_from_shared(&mut self) {
        let latest_version = self.shared.version();
        if latest_version == self.applied_version {
            return;
        }
        let Some(state) = self.shared.try_get() else {
            // Do not block the audio thread; retry on next poll interval.
            return;
        };
        self.applied_version = latest_version;
        self.is_smoothing = true;

        let sr = self.sample_rate as f64;
        self.target_enabled = state.enabled;
        self.target_preamp = db_to_linear(state.effective_preamp_db() as f64);

        // If transitioning from full bypass to active, snap preamp so we don't fade gain unexpectedly
        if state.enabled && self.mix <= BYPASS_EPS {
            self.current_preamp = self.target_preamp;
        }

        // Mark all existing filters inactive first; matched ones will be reactivated
        for f in &mut self.filters {
            f.active = false;
            f.target = BiquadCoeffs::IDENTITY;
        }

        for band in &state.bands {
            if !band.enabled {
                continue;
            }
            let target = compute_biquad(
                band.filter_type,
                sr,
                band.freq as f64,
                band.gain_db as f64,
                band.q as f64,
            );
            if let Some(existing) = self.filters.iter_mut().find(|f| f.id == band.id) {
                existing.active = true;
                existing.target = target;
            } else {
                // New band ramps smoothly from IDENTITY to target
                self.filters.push(BandFilter::new(
                    band.id.clone(),
                    target,
                    self.channels,
                    true,
                ));
            }
        }
    }

    #[inline]
    fn step_frame_smoothing(&mut self) {
        let alpha = self.smooth_alpha;
        let mut still_ramping = false;

        let target_mix = if self.target_enabled { 1.0 } else { 0.0 };
        self.mix += (target_mix - self.mix) * alpha;
        if (target_mix - self.mix).abs() < BYPASS_EPS {
            self.mix = target_mix;
        } else {
            still_ramping = true;
        }

        self.current_preamp += (self.target_preamp - self.current_preamp) * alpha;
        if (self.target_preamp - self.current_preamp).abs() < 1e-6 {
            self.current_preamp = self.target_preamp;
        } else {
            still_ramping = true;
        }

        let mut i = 0;
        while i < self.filters.len() {
            let f = &mut self.filters[i];
            if f.current.max_diff(&f.target) > 1e-7 {
                f.current.lerp_towards(&f.target, alpha);
                still_ramping = true;
            } else {
                f.current = f.target;
            }

            if !f.active && f.current.max_diff(&BiquadCoeffs::IDENTITY) <= 1e-6 {
                self.filters.swap_remove(i);
            } else {
                if !f.active {
                    still_ramping = true;
                }
                i += 1;
            }
        }

        if !self.target_enabled && self.mix <= BYPASS_EPS {
            for f in &mut self.filters {
                f.reset_state();
            }
        }

        self.is_smoothing = still_ramping;
    }
}

impl<S> Iterator for EqualizerSource<S>
where
    S: Source<Item = i16>,
{
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        let raw = self.inner.next()?;
        let ch = self.channel_cursor;
        self.channel_cursor += 1;

        if ch == 0 {
            self.frames_since_poll += 1;
            if self.frames_since_poll >= POLL_FRAMES_INTERVAL {
                self.frames_since_poll = 0;
                self.refresh_from_shared();
            }
        }

        if self.channel_cursor >= self.channels {
            self.channel_cursor = 0;
        }

        let dry = raw as f64 / 32768.0;

        // Zero-CPU bypass when EQ is turned off and fade-out finished
        if !self.target_enabled && self.mix <= BYPASS_EPS {
            return Some(dry as f32);
        }

        if ch == 0 && self.is_smoothing {
            self.step_frame_smoothing();
        }

        let mut wet = dry * self.current_preamp;
        for f in &mut self.filters {
            wet = f.process_sample(wet, ch);
        }

        let mixed = dry + (wet - dry) * self.mix;
        Some(soft_limit(mixed))
    }
}

impl<S> Source for EqualizerSource<S>
where
    S: Source<Item = i16>,
{
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }

    fn channels(&self) -> u16 {
        self.inner.channels()
    }

    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let res = self.inner.try_seek(pos);
        if res.is_ok() {
            self.channel_cursor = 0;
            for f in &mut self.filters {
                f.reset_state();
            }
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestSine {
        freq: f64,
        sample_rate: u32,
        total_samples: usize,
        idx: usize,
        amp: f64,
    }

    impl Iterator for TestSine {
        type Item = i16;
        fn next(&mut self) -> Option<i16> {
            if self.idx >= self.total_samples {
                return None;
            }
            let t = self.idx as f64 / self.sample_rate as f64;
            let v = (2.0 * PI * self.freq * t).sin() * self.amp;
            self.idx += 1;
            Some((v * 32767.0).clamp(-32768.0, 32767.0) as i16)
        }
    }

    impl Source for TestSine {
        fn current_frame_len(&self) -> Option<usize> {
            Some(self.total_samples.saturating_sub(self.idx))
        }
        fn channels(&self) -> u16 {
            1
        }
        fn sample_rate(&self) -> u32 {
            self.sample_rate
        }
        fn total_duration(&self) -> Option<Duration> {
            Some(Duration::from_secs_f64(
                self.total_samples as f64 / self.sample_rate as f64,
            ))
        }
    }

    fn rms(samples: &[f32]) -> f64 {
        let sum_sq: f64 = samples.iter().map(|&x| (x as f64) * (x as f64)).sum();
        (sum_sq / samples.len().max(1) as f64).sqrt()
    }

    #[test]
    fn test_auto_preamp_and_sanitization() {
        let mut state = EqState::default_flat();
        state.bands[3].gain_db = 5.5;
        state.bands[7].gain_db = 9.0;
        state.bands[7].enabled = false; // disabled band shouldn't pull auto-preamp
        state.auto_preamp = true;
        assert!((state.effective_preamp_db() - (-5.5)).abs() < 1e-4);

        state.auto_preamp = false;
        state.preamp_db = 12.0; // out of range
        let clean = state.sanitized();
        assert_eq!(clean.preamp_db, 6.0);
        assert!((clean.effective_preamp_db() - 6.0).abs() < 1e-4);

        // Enforce MAX_PARAMETRIC_BANDS
        let mut many = EqState::default_flat();
        many.bands = (0..24)
            .map(|i| EqBand {
                id: format!("p{i}"),
                enabled: true,
                filter_type: EqFilterType::Peaking,
                freq: 50000.0,
                gain_db: 30.0,
                q: 0.01,
            })
            .collect();
        let clean_many = many.sanitized();
        assert_eq!(clean_many.bands.len(), MAX_PARAMETRIC_BANDS);
        assert_eq!(clean_many.bands[0].freq, 20000.0);
        assert_eq!(clean_many.bands[0].gain_db, 12.0);
        assert_eq!(clean_many.bands[0].q, 0.3);
    }

    #[test]
    fn test_biquad_peaking_boosts_target_frequency() {
        let sr = 48000u32;
        let len = 4800usize; // 100ms

        // Bypass passes identical samples
        let bypass_shared = Arc::new(EqShared::new(EqState::default_flat()));
        let dry: Vec<f32> = TestSine {
            freq: 1000.0,
            sample_rate: sr,
            total_samples: len,
            idx: 0,
            amp: 0.25,
        }
        .map(|s| s as f32 / 32768.0)
        .collect();
        let bypassed: Vec<f32> = EqualizerSource::new(
            TestSine {
                freq: 1000.0,
                sample_rate: sr,
                total_samples: len,
                idx: 0,
                amp: 0.25,
            },
            bypass_shared,
        )
        .collect();
        assert_eq!(dry, bypassed);

        // +6 dB peaking at 1 kHz with auto_preamp disabled
        let mut eq = EqState::default_flat();
        eq.enabled = true;
        eq.auto_preamp = false;
        eq.preamp_db = 0.0;
        eq.bands[5].gain_db = 6.0; // 1 kHz
        let shared = Arc::new(EqShared::new(eq));

        let out_1k: Vec<f32> = EqualizerSource::new(
            TestSine {
                freq: 1000.0,
                sample_rate: sr,
                total_samples: len,
                idx: 0,
                amp: 0.25,
            },
            Arc::clone(&shared),
        )
        .collect();

        let out_100hz: Vec<f32> = EqualizerSource::new(
            TestSine {
                freq: 100.0,
                sample_rate: sr,
                total_samples: len,
                idx: 0,
                amp: 0.25,
            },
            shared,
        )
        .collect();

        let dry_rms = rms(&dry[len / 2..]);
        let rms_1k = rms(&out_1k[len / 2..]);
        let rms_100 = rms(&out_100hz[len / 2..]);
        let boost_db_1k = 20.0 * (rms_1k / dry_rms).log10();
        let diff_db_100 = 20.0 * (rms_100 / dry_rms).log10();
        assert!(boost_db_1k > 5.0 && boost_db_1k < 7.0, "1kHz boost={boost_db_1k}");
        assert!(diff_db_100.abs() < 0.6, "100Hz diff={diff_db_100}");
    }

    #[test]
    fn test_soft_limiter_prevents_clipping_and_live_update_has_no_nan() {
        let mut eq = EqState::default_flat();
        eq.enabled = true;
        eq.auto_preamp = false;
        eq.preamp_db = 6.0;
        eq.bands[5].gain_db = 12.0;
        let shared = Arc::new(EqShared::new(eq));

        let mut src = EqualizerSource::new(
            TestSine {
                freq: 1000.0,
                sample_rate: 44100,
                total_samples: 4000,
                idx: 0,
                amp: 0.95,
            },
            Arc::clone(&shared),
        );

        for i in 0..4000 {
            if i == 1000 {
                let mut next = shared.get();
                next.mode = EqMode::Parametric;
                next.bands.push(EqBand {
                    id: "extra".to_string(),
                    enabled: true,
                    filter_type: EqFilterType::LowShelf,
                    freq: 80.0,
                    gain_db: 12.0,
                    q: 0.707,
                });
                shared.set(next);
            }
            if i == 2500 {
                let mut next = shared.get();
                next.enabled = false;
                shared.set(next);
            }
            let s = src.next().expect("sample");
            assert!(s.is_finite(), "NaN/Inf at sample {i}");
            assert!((-1.0..=1.0).contains(&s), "clipped sample {s} at {i}");
        }
    }

    #[test]
    fn try_get_does_not_block_when_write_lock_held() {
        let shared = EqShared::new(EqState::default_flat());
        {
            let _w = shared.state.write().expect("write lock");
            assert!(shared.try_get().is_none());
        }
        assert!(shared.try_get().is_some());
    }

    #[test]
    fn smoothing_flag_clears_after_ramp_and_reengages_on_update() {
        let mut eq = EqState::default_flat();
        eq.enabled = true;
        let shared = Arc::new(EqShared::new(eq));

        let mut src = EqualizerSource::new(
            TestSine {
                freq: 1000.0,
                sample_rate: 48_000,
                total_samples: 20_000,
                idx: 0,
                amp: 0.4,
            },
            Arc::clone(&shared),
        );
        assert!(!src.is_smoothing);

        let mut next = shared.get();
        next.bands[5].gain_db = 6.0;
        shared.set(next);

        // First poll interval picks up the change and activates smoothing
        for _ in 0..(POLL_FRAMES_INTERVAL as usize) {
            assert!(src.next().is_some());
        }
        assert!(src.is_smoothing);
        assert_eq!(src.applied_version, shared.version());

        // Drain enough samples (~300ms) for 15ms exponential ramp to finish completely
        for _ in 0..14_400 {
            assert!(src.next().is_some());
        }
        assert!(!src.is_smoothing);
    }
}

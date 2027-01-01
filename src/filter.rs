// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

use std::fmt;

use biquad::{Biquad as _, Coefficients, DirectForm2Transposed, Hertz, Q_BUTTERWORTH_F64};

use super::{Bands, FilteredWaveformBin, InputWeighting, WaveformBin, response::power_response};

// Only needed for default initialization.
//
// Adopted from [Superpowered](https://docs.superpowered.com/reference/latest/analyzer)
// which uses a resolution of 150 points/sec.
const DEFAULT_BINS_PER_SEC: f32 = 150.0;

const MIN_SAMPLES_PER_BIN: f64 = 64.0;

// Rekordbox bands: ~200/2000 Hz
// Superpowered bands: 200/1600 Hz
// [Superpowered](https://docs.superpowered.com/reference/latest/analyzer)
//
// By default, adjacent bands share the same crossover frequency and don't overlap, i.e.
// both are attenuated by 6 dB (LR4) at this frequency.

/// Crossover low/mid (low pass and high pass)
const DEFAULT_LOW_MID_CROSSOVER_HZ: f32 = 200.0;

/// Crossover mid/high (low pass and high pass)
const DEFAULT_MID_HIGH_CROSSOVER_HZ: f32 = 2000.0;

/// Crossover frequencies of the 3-band filter
///
/// Adjacent bands share the same crossover frequency by default. Use different
/// frequencies for overlapping bands, i.e. `low_hp_hz < low_lp_hz` for low/mid
/// and `high_hp_hz < high_lp_hz` for mid/high.
///
/// Valid frequencies satisfy the following conditions:
///
/// - `MIN_FREQ_HZ <= low_hp_hz <= low_lp_hz < high_hp_hz <= high_lp_hz <= MAX_FREQ_HZ`
/// - `high_lp_hz` is lower than half the sample rate (Nyquist frequency)
///
/// Violations are reported by [`WaveformFilter::new()`].
#[derive(Debug, Clone, PartialEq)]
pub struct ThreeBandFilterFreqConfig {
    /// Upper end of the low band (low pass)
    pub low_lp_hz: f32,

    /// Lower end of the mid band (high pass)
    pub low_hp_hz: f32,

    /// Upper end of the mid band (low pass)
    pub high_lp_hz: f32,

    /// Lower end of the high band (high pass)
    pub high_hp_hz: f32,
}

impl ThreeBandFilterFreqConfig {
    pub const MIN_FREQ_HZ: f32 = 20.0;
    pub const MAX_FREQ_HZ: f32 = 20_000.0;

    pub const DEFAULT: Self = Self {
        low_lp_hz: DEFAULT_LOW_MID_CROSSOVER_HZ,
        low_hp_hz: DEFAULT_LOW_MID_CROSSOVER_HZ,
        high_lp_hz: DEFAULT_MID_HIGH_CROSSOVER_HZ,
        high_hp_hz: DEFAULT_MID_HIGH_CROSSOVER_HZ,
    };

    fn validate(&self) -> Result<(), WaveformFilterConfigError> {
        let Self {
            low_lp_hz,
            low_hp_hz,
            high_lp_hz,
            high_hp_hz,
        } = *self;
        // All comparisons evaluate to `false` for NaN.
        let valid = low_hp_hz >= Self::MIN_FREQ_HZ
            && low_hp_hz <= low_lp_hz // Overlapping mids with lows
            && low_lp_hz < high_hp_hz // Non-empty mids
            && high_hp_hz <= high_lp_hz // Overlapping mids with highs
            && high_lp_hz <= Self::MAX_FREQ_HZ;
        if !valid {
            return Err(WaveformFilterConfigError::InvalidFilterFreqs);
        }
        Ok(())
    }

    /// Highest of all frequencies, if valid
    const fn max_freq_hz(&self) -> f32 {
        self.high_lp_hz
    }
}

impl Default for ThreeBandFilterFreqConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Invalid sample rate or [`WaveformFilterConfig`]
///
/// Returned by [`WaveformFilter::new()`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WaveformFilterConfigError {
    /// The sample rate is not finite and positive.
    InvalidSampleRate,

    /// The number of bins per second is not finite and positive.
    InvalidBinsPerSec,

    /// The filter frequencies are out of range or not ordered as required.
    ///
    /// See also: [`ThreeBandFilterFreqConfig`]
    InvalidFilterFreqs,

    /// The sample rate is not greater than twice the highest filter frequency.
    ///
    /// [`InputWeighting::A`] requires a sample rate greater than 2000 Hz,
    /// independent of the crossover frequencies.
    SampleRateTooLow,
}

impl fmt::Display for WaveformFilterConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSampleRate => "sample rate must be finite and positive",
            Self::InvalidBinsPerSec => "bins per second must be finite and positive",
            Self::InvalidFilterFreqs => "filter frequencies are out of range or not ordered",
            Self::SampleRateTooLow => {
                "sample rate must be greater than twice the highest filter frequency"
            }
        })
    }
}

impl std::error::Error for WaveformFilterConfigError {}

fn new_coefficients(
    filter_type: biquad::Type<f64>,
    sample_rate_hz: f32,
    cutoff_hz: f32,
) -> Coefficients<f64> {
    let fs = Hertz::<f64>::from_hz(sample_rate_hz).expect("validated sample rate");
    let f0 = Hertz::<f64>::from_hz(cutoff_hz).expect("validated frequency");
    Coefficients::from_params(filter_type, fs, f0, Q_BUTTERWORTH_F64).expect("validated params")
}

/// The maximum absolute value of input samples, i.e. about +12 dBFS
///
/// Leaves enough headroom for loud tracks. Greater values are most likely
/// caused by corrupt data. A single one of them would otherwise dwarf the
/// remaining track when normalizing it.
const MAX_SAMPLE_LEVEL: f32 = 4.0;

/// Filter states with a lower magnitude are flushed to zero.
///
/// Far below any audible level, but large enough that neither the products
/// with filter coefficients nor the squared output values become subnormal.
const MIN_FILTER_STATE: f64 = 1e-30;

/// Flush both states at once.
///
/// The states of slow filters almost cancel out each other. Flushing only one
/// of them would excite the filter again and it never settles.
fn flush_to_zero(filter: &mut DirectForm2Transposed<f64>) {
    if filter.s1.abs() < MIN_FILTER_STATE && filter.s2.abs() < MIN_FILTER_STATE {
        filter.reset_state();
    }
}

/// Run a sample through cascaded filters
///
/// The state of recursive filters decays exponentially when the signal fades
/// into silence. It must not become subnormal, because calculations with
/// subnormal values are very slow on many CPUs.
fn run_cascade(filters: &mut [DirectForm2Transposed<f64>], sample: f64) -> f64 {
    filters.iter_mut().fold(sample, |sample, filter| {
        let output = filter.run(sample);
        flush_to_zero(filter);
        output
    })
}

// 3-band crossover using 4th-order Linkwitz-Riley (LR4) LP/HP filters, i.e. 2
// cascaded 2nd-order Butterworth filters each. The mid band is the result of
// both a HP and a LP filter.
//
// Uses `f64`, because the precision of `f32` coefficients is insufficient for
// cutoff frequencies that are very low compared to the sample rate.
//
// Explicit SIMD is not needed: Running the first two stages of all bands in 4
// parallel lanes (auto-vectorized for baseline x86-64) was not measurably faster
// than these scalar cascades. One minute of stereo audio takes about 0.1 s.
#[derive(Debug)]
struct ThreeBandStages<T> {
    input: Vec<T>,
    low_lp: [T; 2],
    mid_bp: [T; 4],
    high_hp: [T; 2],
}

/// The coefficients of all filters in a [`ThreeBandFilterBank`]
type ThreeBandCoefficients = ThreeBandStages<Coefficients<f64>>;

/// The stateful filters of a single channel
type ThreeBandFilterBank = ThreeBandStages<DirectForm2Transposed<f64>>;

impl ThreeBandCoefficients {
    /// Both the sample rate and the frequencies must have been validated.
    fn new(
        sample_rate_hz: f32,
        input_weighting: InputWeighting,
        config: &ThreeBandFilterFreqConfig,
    ) -> Self {
        let ThreeBandFilterFreqConfig {
            low_lp_hz,
            low_hp_hz,
            high_lp_hz,
            high_hp_hz,
        } = *config;
        let low_lp = new_coefficients(biquad::Type::LowPass, sample_rate_hz, low_lp_hz);
        let low_hp = new_coefficients(biquad::Type::HighPass, sample_rate_hz, low_hp_hz);
        let high_lp = new_coefficients(biquad::Type::LowPass, sample_rate_hz, high_lp_hz);
        let high_hp = new_coefficients(biquad::Type::HighPass, sample_rate_hz, high_hp_hz);
        Self {
            input: input_weighting.sections(f64::from(sample_rate_hz)),
            low_lp: [low_lp, low_lp],
            mid_bp: [low_hp, low_hp, high_lp, high_lp],
            high_hp: [high_hp, high_hp],
        }
    }

    /// The factors by which the power of a frequency is changed
    ///
    /// The frequency is relative to the sample rate.
    fn power_response(&self, freq: f64) -> Bands<f64> {
        let Self {
            input,
            low_lp,
            mid_bp,
            high_hp,
        } = self;
        let all = power_response(input, freq);
        Bands {
            all,
            low: all * power_response(low_lp, freq),
            mid: all * power_response(mid_bp, freq),
            high: all * power_response(high_hp, freq),
        }
    }
}

impl ThreeBandFilterBank {
    fn new(coefficients: &ThreeBandCoefficients) -> Self {
        let ThreeBandCoefficients {
            input,
            low_lp,
            mid_bp,
            high_hp,
        } = coefficients;
        Self {
            input: input
                .iter()
                .copied()
                .map(DirectForm2Transposed::new)
                .collect(),
            low_lp: low_lp.map(DirectForm2Transposed::new),
            mid_bp: mid_bp.map(DirectForm2Transposed::new),
            high_hp: high_hp.map(DirectForm2Transposed::new),
        }
    }

    fn run(&mut self, sample: f32) -> Bands<f64> {
        // A single non-finite sample would permanently corrupt the state of
        // the recursive filters. Replace it with silence.
        let sample = if sample.is_finite() {
            sample.clamp(-MAX_SAMPLE_LEVEL, MAX_SAMPLE_LEVEL)
        } else {
            0.0
        };
        let Self {
            input,
            low_lp,
            mid_bp,
            high_hp,
        } = self;
        let all = run_cascade(input, f64::from(sample));
        let low = run_cascade(low_lp, all);
        let mid = run_cascade(mid_bp, all);
        let high = run_cascade(high_hp, all);
        Bands {
            all,
            low,
            mid,
            high,
        }
    }
}

#[derive(Debug, Default)]
struct WaveformBinAccumulator {
    peak: f64,
    rms_sum: f64,
}

impl WaveformBinAccumulator {
    fn add_sample(&mut self, sample: f64) {
        self.peak = self.peak.max(sample.abs());
        self.rms_sum += sample * sample;
    }

    fn finish(self, rms_div: f64) -> WaveformBin {
        debug_assert!(rms_div > 0.0);
        let Self { peak, rms_sum } = self;
        // For a sinusoidal signal, the peak value equals `SQRT_2` times the
        // RMS. This is a good enough approximation of our expected input
        // signal and we scale the RMS accordingly.
        let energy = (rms_sum / rms_div).sqrt() * std::f64::consts::SQRT_2;
        // Values might exceed 1, but remain finite as `f32`, because the level
        // of the input samples is limited.
        #[expect(clippy::cast_possible_truncation)]
        WaveformBin {
            peak: peak as f32,
            energy: energy as f32,
        }
    }
}

#[derive(Debug, Default)]
struct FilteredWaveformBinAccumulator {
    sample_count: u64,
    bands: Bands<WaveformBinAccumulator>,
}

impl FilteredWaveformBinAccumulator {
    fn add_sample(&mut self, sample: Bands<f64>) {
        self.sample_count += 1;
        for (band, sample) in self.bands.each_mut().into_iter().zip(sample.into_array()) {
            band.add_sample(sample);
        }
    }

    /// Missing samples are considered as silence.
    fn finish(self, missing_sample_count: f64) -> Option<FilteredWaveformBin> {
        debug_assert!(missing_sample_count >= 0.0);
        let Self {
            sample_count,
            bands,
        } = self;
        if sample_count == 0 {
            return None;
        }
        #[expect(clippy::cast_precision_loss)]
        let rms_div = sample_count as f64 + missing_sample_count;
        Some(bands.map(|band| band.finish(rms_div)))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WaveformFilterConfig {
    /// Requested number of bins per second
    ///
    /// Must be finite and positive.
    ///
    /// Each bin covers at least 64 samples. The effective number of bins per
    /// second is lower than requested if the sample rate is too low. Use
    /// [`WaveformFilter::bins_per_sec()`] for positioning bins in time.
    pub bins_per_sec: f32,

    /// Shaping of the input signal before splitting it into bands
    ///
    /// Affects all values, including those of the unfiltered signal.
    ///
    /// Disabled by default ([`InputWeighting::Flat`]), because A-weighting
    /// nearly erases kicks from the waveform.
    pub input_weighting: InputWeighting,

    /// Crossover frequencies
    pub filter_freqs: ThreeBandFilterFreqConfig,
}

impl WaveformFilterConfig {
    pub const DEFAULT: Self = Self {
        bins_per_sec: DEFAULT_BINS_PER_SEC,
        input_weighting: InputWeighting::Flat,
        filter_freqs: ThreeBandFilterFreqConfig::DEFAULT,
    };

    /// Effective, average number of samples per bin and channel
    ///
    /// See also: [`WaveformFilter::samples_per_bin()`]
    fn samples_per_bin(&self, sample_rate_hz: f32) -> f64 {
        (f64::from(sample_rate_hz) / f64::from(self.bins_per_sec)).max(MIN_SAMPLES_PER_BIN)
    }

    fn validate(&self, sample_rate_hz: f32) -> Result<(), WaveformFilterConfigError> {
        let Self {
            bins_per_sec,
            input_weighting,
            filter_freqs,
        } = self;
        if !sample_rate_hz.is_finite() || sample_rate_hz <= 0.0 {
            return Err(WaveformFilterConfigError::InvalidSampleRate);
        }
        if !bins_per_sec.is_finite() || *bins_per_sec <= 0.0 {
            return Err(WaveformFilterConfigError::InvalidBinsPerSec);
        }
        filter_freqs.validate()?;
        let max_freq_hz = f64::from(filter_freqs.max_freq_hz()).max(input_weighting.max_freq_hz());
        if max_freq_hz >= f64::from(sample_rate_hz) / 2.0 {
            return Err(WaveformFilterConfigError::SampleRateTooLow);
        }
        Ok(())
    }
}

impl Default for WaveformFilterConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Debug)]
pub struct WaveformFilter {
    sample_rate_hz: f32,
    pending_samples_count: f64,
    samples_per_bin: f64,
    /// Shared by the filter banks of all channels
    coefficients: ThreeBandCoefficients,
    /// One for each channel, added on demand
    filter_banks: Vec<ThreeBandFilterBank>,
    filtered_accumulator: FilteredWaveformBinAccumulator,
}

impl WaveformFilter {
    /// Create a new filter
    ///
    /// The sample rate of the input signal must be finite and greater than twice
    /// the highest filter frequency. [`InputWeighting::A`] requires more than
    /// 2000 Hz in any case.
    ///
    /// Returns an error if the sample rate or the configuration is invalid.
    pub fn new(
        sample_rate_hz: f32,
        config: WaveformFilterConfig,
    ) -> Result<Self, WaveformFilterConfigError> {
        config.validate(sample_rate_hz)?;
        let samples_per_bin = config.samples_per_bin(sample_rate_hz);
        let WaveformFilterConfig {
            bins_per_sec: _,
            input_weighting,
            filter_freqs,
        } = config;
        Ok(Self {
            sample_rate_hz,
            pending_samples_count: 0.0,
            samples_per_bin,
            coefficients: ThreeBandCoefficients::new(
                sample_rate_hz,
                input_weighting,
                &filter_freqs,
            ),
            filter_banks: Vec::with_capacity(2),
            filtered_accumulator: Default::default(),
        })
    }

    /// Effective, average number of samples per bin and channel
    ///
    /// Not necessarily an integer. The number of samples in individual bins
    /// may vary accordingly.
    #[must_use]
    pub const fn samples_per_bin(&self) -> f64 {
        self.samples_per_bin
    }

    /// Effective, average number of bins per second
    ///
    /// Might be lower than the requested [`WaveformFilterConfig::bins_per_sec`].
    #[must_use]
    pub fn bins_per_sec(&self) -> f64 {
        self.sample_rate_hz() / self.samples_per_bin
    }

    /// Sample rate of the input signal
    pub(crate) fn sample_rate_hz(&self) -> f64 {
        f64::from(self.sample_rate_hz)
    }

    /// The factors by which the filter changes the power of a frequency
    ///
    /// Includes the input weighting.
    pub(crate) fn power_response(&self, freq_hz: f64) -> Bands<f64> {
        self.coefficients
            .power_response(freq_hz / self.sample_rate_hz())
    }

    /// Add the next sample of a mono signal
    ///
    /// See also: [`Self::add_frame()`]
    pub fn add_sample(&mut self, sample: f32) -> Option<FilteredWaveformBin> {
        self.add_frame(&[sample])
    }

    /// Add the next frame, i.e. one sample for each channel
    ///
    /// Returns the preceding bin if it has been completed.
    ///
    /// All channels are analyzed separately. Each bin contains the maximum
    /// peak and the average energy of all channels. In contrast to a mono
    /// downmix, channels with opposite phases do not cancel out each other.
    ///
    /// All frames should contain the same number of channels. Channels that have
    /// been added so far, but are missing in a frame are treated as silence. An
    /// empty frame is treated as mono silence if there are no channels yet.
    ///
    /// Non-finite samples (NaN or infinite) are treated as silence. All other
    /// samples are limited to the range `-4..=4` (about +12 dBFS), because
    /// greater values are most likely caused by corrupt data.
    pub fn add_frame(&mut self, frame: &[f32]) -> Option<FilteredWaveformBin> {
        let next_bin = if self.pending_samples_count >= self.samples_per_bin {
            self.pending_samples_count -= self.samples_per_bin;
            std::mem::take(&mut self.filtered_accumulator).finish(0.0)
        } else {
            None
        };
        while self.filter_banks.len() < frame.len().max(1) {
            self.filter_banks
                .push(ThreeBandFilterBank::new(&self.coefficients));
        }
        // The filters of missing channels must not pause. Otherwise they would
        // continue with an outdated state as soon as the channel returns.
        let samples = frame.iter().copied().chain(std::iter::repeat(0.0));
        for (filter_bank, sample) in self.filter_banks.iter_mut().zip(samples) {
            self.filtered_accumulator
                .add_sample(filter_bank.run(sample));
        }
        self.pending_samples_count += 1.0;
        next_bin
    }

    /// Finish the last bin
    ///
    /// The last bin might cover fewer samples than all preceding bins. The
    /// missing samples are considered as silence. Otherwise very few samples
    /// could result in the loudest bin of the whole track.
    #[must_use]
    pub fn finish(self) -> Option<FilteredWaveformBin> {
        let missing_frame_count = (self.samples_per_bin - self.pending_samples_count)
            .ceil()
            .max(0.0);
        #[expect(clippy::cast_precision_loss)]
        let channel_count = self.filter_banks.len() as f64;
        self.filtered_accumulator
            .finish(missing_frame_count * channel_count)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::{
        FilteredWaveformVal, SpectralColorConfig, blended_spectral_colors, normalize_bins,
        waveform::tests::{assert_near, assert_near_by},
    };

    use super::*;

    pub(crate) const SAMPLE_RATE_HZ: f32 = 44_100.0;

    fn collect_frame_bins(
        mut filter: WaveformFilter,
        frames: impl IntoIterator<Item = impl AsRef<[f32]>>,
    ) -> Vec<FilteredWaveformBin> {
        let mut bins: Vec<_> = frames
            .into_iter()
            .filter_map(|frame| filter.add_frame(frame.as_ref()))
            .collect();
        bins.extend(filter.finish());
        bins
    }

    pub(crate) fn collect_bins(
        filter: WaveformFilter,
        samples: impl IntoIterator<Item = f32>,
    ) -> Vec<FilteredWaveformBin> {
        collect_frame_bins(filter, samples.into_iter().map(|sample| [sample]))
    }

    /// 1 second of a full-scale sine wave with [`SAMPLE_RATE_HZ`]
    fn sine(freq_hz: f32) -> impl Iterator<Item = f32> {
        (0..44_100u16).map(move |index| {
            let secs = f32::from(index) / SAMPLE_RATE_HZ;
            (std::f32::consts::TAU * freq_hz * secs).sin()
        })
    }

    pub(crate) fn new_filter(sample_rate_hz: f32, config: WaveformFilterConfig) -> WaveformFilter {
        WaveformFilter::new(sample_rate_hz, config).expect("valid config")
    }

    pub(crate) fn default_filter() -> WaveformFilter {
        new_filter(SAMPLE_RATE_HZ, Default::default())
    }

    fn new_err(sample_rate_hz: f32, config: WaveformFilterConfig) -> WaveformFilterConfigError {
        WaveformFilter::new(sample_rate_hz, config).expect_err("invalid config")
    }

    #[test]
    fn non_finite_samples_are_silence() {
        for sample in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let samples = std::iter::once(sample).chain(std::iter::repeat_n(0.0, 1000));
            let bins = collect_bins(default_filter(), samples);
            assert!(bins.len() > 1);
            for bin in bins {
                assert_eq!(bin, FilteredWaveformBin::default());
            }
        }
    }

    #[test]
    fn filter_state_decays_to_zero_without_subnormals() {
        let mut filter_bank = ThreeBandFilterBank::new(&ThreeBandCoefficients::new(
            SAMPLE_RATE_HZ,
            InputWeighting::A,
            &ThreeBandFilterFreqConfig::DEFAULT,
        ));
        let states = |filter_bank: &ThreeBandFilterBank| {
            let ThreeBandFilterBank {
                input,
                low_lp,
                mid_bp,
                high_hp,
            } = filter_bank;
            input
                .iter()
                .chain(low_lp)
                .chain(mid_bp)
                .chain(high_hp)
                .flat_map(|filter| [filter.s1, filter.s2])
                .collect::<Vec<_>>()
        };
        // An impulse, followed by 2 seconds of silence
        for sample in std::iter::once(1.0).chain(std::iter::repeat_n(0.0, 88_200)) {
            for val in filter_bank.run(sample).into_array() {
                assert!(!val.is_subnormal());
                assert!(!(val * val).is_subnormal());
            }
            for state in states(&filter_bank) {
                assert!(!state.is_subnormal());
            }
        }
        for state in states(&filter_bank) {
            assert_eq!(state, 0.0);
        }
    }

    #[test]
    fn slow_filters_settle_to_zero() {
        for impulse in [1.0, 0.3, -0.7] {
            let filter = new_filter(
                SAMPLE_RATE_HZ,
                WaveformFilterConfig {
                    filter_freqs: ThreeBandFilterFreqConfig {
                        low_lp_hz: 20.0,
                        low_hp_hz: 20.0,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
            // Followed by 3 seconds of silence
            let samples = std::iter::once(impulse).chain(std::iter::repeat_n(0.0, 132_300));
            let bins = collect_bins(filter, samples);
            assert_eq!(bins.last(), Some(&FilteredWaveformBin::default()));
        }
    }

    #[test]
    fn extreme_samples_are_limited() {
        // 3 complete bins
        let samples = [f32::MAX, f32::MIN].into_iter().cycle().take(882);
        for bin in collect_bins(default_filter(), samples) {
            assert_eq!(bin.all.peak, MAX_SAMPLE_LEVEL);
            assert_near(bin.all.energy, MAX_SAMPLE_LEVEL * std::f32::consts::SQRT_2);
            for WaveformBin { peak, energy } in bin.into_array() {
                assert!(peak.is_finite());
                assert!(energy.is_finite());
            }
        }
    }

    #[test]
    fn corrupt_sample_does_not_conceal_the_track() {
        for corrupt in [1e10, -1e10, f32::MAX] {
            let mut samples = sine(750.0).collect::<Vec<_>>();
            samples[22_050] = corrupt;
            let mut bins = collect_bins(default_filter(), samples);
            normalize_bins(&mut bins);
            for bin in bins {
                assert!(bin.all.peak > 0.2, "{}", bin.all.peak);
                assert!(bin.all.energy > 0.9, "{}", bin.all.energy);
            }
        }
    }

    #[test]
    fn loud_signals_are_not_clamped() {
        // The RMS of a square wave equals its peak.
        // 3 complete bins
        let samples = [1.5, -1.5].into_iter().cycle().take(882);
        for bin in collect_bins(default_filter(), samples) {
            assert_eq!(bin.all.peak, 1.5);
            assert_near(bin.all.energy, 1.5 * std::f32::consts::SQRT_2);
        }
    }

    #[test]
    fn quiet_signals_keep_their_color() {
        let filter = default_filter();
        let vals_per_sec = filter.bins_per_sec();
        let config = SpectralColorConfig::for_filter(&filter);
        let colors = |gain: f32| {
            let samples = sine(60.0)
                .zip(sine(600.0))
                .zip(sine(6000.0))
                .map(|((low, mid), high)| gain * (0.5 * low + 0.3 * mid + 0.1 * high));
            let bins = collect_bins(default_filter(), samples);
            let peak = bins[bins.len() / 2].peak();
            blended_spectral_colors([peak], vals_per_sec, &config)[0].expect("color")
        };
        let loud = colors(1.0);
        // -80 dB
        let quiet = colors(0.0001);
        assert_near_by(quiet.0, loud.0, 1e-3);
        assert_near_by(quiet.1, loud.1, 1e-3);
        assert_near_by(quiet.2, loud.2, 1e-3);
    }

    /// The peak values of all bands for a full-scale sine wave
    fn sine_peak(freq_hz: f32) -> FilteredWaveformVal {
        let filter = new_filter(
            SAMPLE_RATE_HZ,
            WaveformFilterConfig {
                // Each bin must cover at least half a period.
                bins_per_sec: 10.0,
                ..Default::default()
            },
        );
        let bins = collect_bins(filter, sine(freq_hz));
        bins[bins.len() / 2].peak()
    }

    #[test]
    fn a_weighting_attenuates_bass() {
        let filter = new_filter(
            SAMPLE_RATE_HZ,
            WaveformFilterConfig {
                input_weighting: InputWeighting::A,
                ..Default::default()
            },
        );
        let samples = sine(50.0)
            .zip(sine(1000.0))
            .map(|(a, b)| f32::midpoint(a, b));
        let bins = collect_bins(filter, samples);
        let peak = FilteredWaveformBin::merge(&bins[bins.len() / 2..]).peak();
        assert!(peak.low < 0.02, "{}", peak.low);
        assert!(peak.mid > 0.4, "{}", peak.mid);
        assert!(peak.all < 0.55, "{}", peak.all);
    }

    #[test]
    fn identical_channels_equal_mono() {
        let mono = collect_bins(default_filter(), sine(100.0));
        let stereo = collect_frame_bins(default_filter(), sine(100.0).map(|sample| [sample; 2]));
        assert_eq!(mono.len(), stereo.len());
        for (mono, stereo) in mono.iter().zip(&stereo) {
            assert_eq!(mono.peak(), stereo.peak());
            assert_near(mono.all.energy, stereo.all.energy);
            assert_near(mono.low.energy, stereo.low.energy);
        }
    }

    #[test]
    fn opposite_phases_do_not_cancel_out() {
        let mono = collect_bins(default_filter(), sine(100.0));
        let stereo = collect_frame_bins(
            default_filter(),
            sine(100.0).map(|sample| [sample, -sample]),
        );
        for (mono, stereo) in mono.iter().zip(&stereo) {
            assert_eq!(mono.peak(), stereo.peak());
        }
    }

    #[test]
    fn single_channel_has_half_the_power() {
        let mono = collect_bins(default_filter(), sine(100.0));
        let stereo = collect_frame_bins(default_filter(), sine(100.0).map(|sample| [sample, 0.0]));
        for (mono, stereo) in mono.iter().zip(&stereo) {
            assert_eq!(mono.peak(), stereo.peak());
            let expected = mono.all.energy * std::f32::consts::FRAC_1_SQRT_2;
            assert_near(stereo.all.energy, expected);
        }
    }

    #[test]
    fn empty_frames_are_silence() {
        let mut filter = default_filter();
        let bins = (0..=294)
            .filter_map(|_| filter.add_frame(&[]))
            .collect::<Vec<_>>();
        assert_eq!(bins, [FilteredWaveformBin::default()]);
    }

    #[test]
    fn empty_frames_are_silence_on_all_channels() {
        let bins = |silence: &[f32]| {
            let signal = std::iter::repeat_n([0.5, -0.25].as_slice(), 147);
            let frames = signal.chain(std::iter::repeat_n(silence, 294));
            collect_frame_bins(default_filter(), frames)
        };
        assert_eq!(bins(&[]), bins(&[0.0, 0.0]));
    }

    #[test]
    fn missing_channels_are_silence() {
        let bins = |short_frame: &[f32]| {
            let signal = std::iter::repeat_n([0.5, -0.25].as_slice(), 147);
            let frames = signal
                .chain(std::iter::repeat_n(short_frame, 2940))
                // The 2nd channel returns, but remains silent.
                .chain(std::iter::repeat_n([0.1, 0.0].as_slice(), 147));
            collect_frame_bins(default_filter(), frames)
        };
        assert_eq!(bins(&[0.1]), bins(&[0.1, 0.0]));
    }

    #[test]
    fn default_bands_separate_frequencies() {
        let peak = sine_peak(50.0);
        assert!(peak.all > 0.99 && peak.low > 0.99 && peak.mid < 0.02 && peak.high < 0.001);
        let peak = sine_peak(500.0);
        assert!(peak.all > 0.99 && peak.low < 0.03 && peak.mid > 0.95 && peak.high < 0.04);
        let peak = sine_peak(8000.0);
        assert!(peak.all > 0.99 && peak.low < 0.001 && peak.mid < 0.01 && peak.high > 0.99);
    }

    #[test]
    fn energy_of_a_sine_wave_equals_its_peak() {
        // Exactly 5 periods per bin
        let samples = sine(750.0).map(|sample| 0.5 * sample);
        let bins = collect_bins(default_filter(), samples);
        for bin in bins {
            assert_near_by(bin.all.peak, 0.5, 0.001);
            assert_near_by(bin.all.energy, 0.5, 0.001);
        }
    }

    #[test]
    fn last_bin_is_incomplete() {
        let bins =
            |num_samples| collect_bins(default_filter(), std::iter::repeat_n(0.5, num_samples));
        assert_eq!(bins(0).len(), 0);
        assert_eq!(bins(1).len(), 1);
        assert_eq!(bins(294).len(), 1);
        assert_eq!(bins(295).len(), 2);
        // The missing samples are silence.
        let [first, last] = bins(295)[..] else {
            unreachable!()
        };
        assert_eq!(last.all.peak, first.all.peak);
        let expected = first.all.energy / 294f32.sqrt();
        assert_near(last.all.energy, expected);
    }

    #[test]
    fn last_bin_equals_padding_with_silence() {
        // Both integer and fractional numbers of samples per bin
        for bins_per_sec in [150.0, 170.0] {
            let bins = |num_samples, num_padding| {
                let filter = new_filter(
                    SAMPLE_RATE_HZ,
                    WaveformFilterConfig {
                        bins_per_sec,
                        ..Default::default()
                    },
                );
                let frames = std::iter::repeat_n([0.5, -0.3], num_samples)
                    .chain(std::iter::repeat_n([0.0; 2], num_padding));
                collect_frame_bins(filter, frames)
            };
            for num_samples in (1..300).chain(500..530) {
                let actual = bins(num_samples, 0);
                let index = actual.len() - 1;
                // Followed by at least one more bin
                let expected = bins(num_samples, 600)[index];
                // The other bands are still ringing.
                assert_eq!(actual[index].all, expected.all, "{num_samples}");
            }
        }
    }

    #[test]
    fn slopes_of_adjacent_bands_are_symmetric() {
        const LOW_MID_HZ: f32 = DEFAULT_LOW_MID_CROSSOVER_HZ;
        const MID_HIGH_HZ: f32 = DEFAULT_MID_HIGH_CROSSOVER_HZ;
        let assert_roughly = |actual, expected| assert_near_by(actual, expected, 0.01);
        // -6 dB at the crossover frequencies
        assert_roughly(sine_peak(LOW_MID_HZ).low, 0.5);
        assert_roughly(sine_peak(LOW_MID_HZ).mid, 0.5);
        assert_roughly(sine_peak(MID_HIGH_HZ).mid, 0.5);
        assert_roughly(sine_peak(MID_HIGH_HZ).high, 0.5);
        // 4th order: 1 / (1 + 2^4) at a distance of one octave
        assert_roughly(sine_peak(LOW_MID_HZ / 2.0).mid, 1.0 / 17.0);
        assert_roughly(sine_peak(LOW_MID_HZ * 2.0).low, 1.0 / 17.0);
        assert_roughly(sine_peak(MID_HIGH_HZ / 2.0).high, 1.0 / 17.0);
        assert_roughly(sine_peak(MID_HIGH_HZ * 2.0).mid, 1.0 / 17.0);
    }

    #[test]
    fn adjacent_bands_may_overlap() {
        let filter = || {
            new_filter(
                SAMPLE_RATE_HZ,
                WaveformFilterConfig {
                    // Each bin must cover at least half a period.
                    bins_per_sec: 10.0,
                    filter_freqs: ThreeBandFilterFreqConfig {
                        low_hp_hz: 100.0,
                        low_lp_hz: 400.0,
                        high_hp_hz: 1000.0,
                        high_lp_hz: 4000.0,
                    },
                    ..Default::default()
                },
            )
        };
        let peak = |freq_hz| {
            let bins = collect_bins(filter(), sine(freq_hz));
            bins[bins.len() / 2].peak()
        };
        // Both bands contain the frequencies in between.
        let low_mid = peak(200.0);
        assert!(low_mid.low > 0.9 && low_mid.mid > 0.9);
        let mid_high = peak(2000.0);
        assert!(mid_high.mid > 0.9 && mid_high.high > 0.9);
    }

    #[test]
    fn reject_invalid_sample_rate() {
        for sample_rate_hz in [0.0, -44_100.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                new_err(sample_rate_hz, Default::default()),
                WaveformFilterConfigError::InvalidSampleRate
            );
        }
    }

    #[test]
    fn reject_sample_rate_below_nyquist() {
        assert_eq!(
            new_err(4000.0, Default::default()),
            WaveformFilterConfigError::SampleRateTooLow
        );
        assert!(WaveformFilter::new(4001.0, Default::default()).is_ok());
    }

    #[test]
    fn reject_sample_rate_too_low_for_a_weighting() {
        let config = |input_weighting| WaveformFilterConfig {
            input_weighting,
            filter_freqs: ThreeBandFilterFreqConfig {
                high_hp_hz: 400.0,
                high_lp_hz: 450.0,
                ..Default::default()
            },
            ..Default::default()
        };
        for sample_rate_hz in [1000.0, 1200.0, 2000.0] {
            assert_eq!(
                new_err(sample_rate_hz, config(InputWeighting::A)),
                WaveformFilterConfigError::SampleRateTooLow
            );
            assert!(WaveformFilter::new(sample_rate_hz, config(InputWeighting::Flat)).is_ok());
        }
        assert!(WaveformFilter::new(2001.0, config(InputWeighting::A)).is_ok());
    }

    #[test]
    fn reject_invalid_bins_per_sec() {
        for bins_per_sec in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                new_err(
                    SAMPLE_RATE_HZ,
                    WaveformFilterConfig {
                        bins_per_sec,
                        ..Default::default()
                    }
                ),
                WaveformFilterConfigError::InvalidBinsPerSec
            );
        }
    }

    #[test]
    fn reject_invalid_filter_freqs() {
        const DEFAULT: ThreeBandFilterFreqConfig = ThreeBandFilterFreqConfig::DEFAULT;
        for filter_freqs in [
            // Swapped
            ThreeBandFilterFreqConfig {
                low_lp_hz: 1600.0,
                high_hp_hz: 200.0,
                ..DEFAULT
            },
            ThreeBandFilterFreqConfig {
                low_hp_hz: 19.0,
                ..DEFAULT
            },
            ThreeBandFilterFreqConfig {
                high_lp_hz: 20_001.0,
                ..DEFAULT
            },
            ThreeBandFilterFreqConfig {
                low_lp_hz: f32::NAN,
                ..DEFAULT
            },
        ] {
            assert_eq!(
                new_err(
                    SAMPLE_RATE_HZ,
                    WaveformFilterConfig {
                        filter_freqs,
                        ..Default::default()
                    }
                ),
                WaveformFilterConfigError::InvalidFilterFreqs
            );
        }
    }

    #[test]
    fn effective_bins_per_sec() {
        let filter = default_filter();
        assert_eq!(filter.samples_per_bin(), 294.0);
        assert_eq!(filter.bins_per_sec(), 150.0);

        // Limited by the minimum number of samples per bin
        let filter = new_filter(8000.0, Default::default());
        assert_eq!(filter.samples_per_bin(), 64.0);
        assert_eq!(filter.bins_per_sec(), 125.0);
        assert_eq!(
            collect_bins(filter, std::iter::repeat_n(0.0, 8000)).len(),
            125
        );
    }

    #[test]
    fn huge_bins_are_completed() {
        // More samples per bin than `f32` is able to count
        let mut filter = new_filter(
            SAMPLE_RATE_HZ,
            WaveformFilterConfig {
                bins_per_sec: 0.002,
                ..Default::default()
            },
        );
        assert!(filter.samples_per_bin > 16_777_216.0);
        // Skip ahead instead of adding millions of samples.
        filter.pending_samples_count = filter.samples_per_bin.floor() - 1.0;
        assert!(filter.add_sample(0.0).is_none());
        assert!(filter.add_sample(0.0).is_none());
        assert!(filter.add_sample(0.0).is_some());
    }

    #[test]
    fn low_band_level_with_low_cutoff_and_high_sample_rate() {
        let filter = new_filter(
            192_000.0,
            WaveformFilterConfig {
                filter_freqs: ThreeBandFilterFreqConfig {
                    low_lp_hz: 20.0,
                    low_hp_hz: 20.0,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        // The low pass filter must settle to unity gain for a constant signal.
        let bins = collect_bins(filter, std::iter::repeat_n(0.25, 192_000));
        let bin = bins.last().unwrap();
        assert_near_by(bin.low.peak, bin.all.peak, 0.004);
        assert_near_by(bin.low.energy, bin.all.energy, 0.004);
    }
}

// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

//! Pleasant colors for displaying waveforms.

use std::borrow::Borrow;

use super::{Bands, FilteredWaveformVal, WaveformFilter, waveform::relative_band_powers};

/// The color of each frequency band
///
/// All colors are sRGB (red, green, blue) with components in the range `0..=1`.
/// Values out of range are clamped and NaN is treated as 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectralPalette {
    pub low: (f32, f32, f32),
    pub mid: (f32, f32, f32),
    pub high: (f32, f32, f32),
}

impl SpectralPalette {
    /// Primary colors: red, green, blue
    pub const PRIMARY: Self = Self {
        low: (1.0, 0.0, 0.0),
        mid: (0.0, 1.0, 0.0),
        high: (0.0, 0.0, 1.0),
    };

    /// Softer variants of red, green, blue
    pub const SOFT: Self = Self {
        low: (1.0, 0.235, 0.196),
        mid: (0.275, 0.863, 0.431),
        high: (0.275, 0.51, 1.0),
    };
}

impl Default for SpectralPalette {
    fn default() -> Self {
        Self::SOFT
    }
}

/// Assumed frequency range of music
///
/// See also: [`SpectralGains::for_filter()`]
const MUSIC_MIN_FREQ_HZ: f64 = 30.0;
const MUSIC_MAX_FREQ_HZ: f64 = 16_000.0;

/// Number of steps for integrating the power of all bands
///
/// About 28 steps per octave
const INTEGRATION_STEPS: u32 = 256;

/// Maximum gain of a band compared to the band with the most power (30 dB)
///
/// Bands that are almost empty for extreme crossover frequencies or low sample
/// rates would otherwise get huge gains that only amplify noise.
const MAX_RELATIVE_GAIN: f64 = 32.0;

/// The gain of each frequency band for mixing colors
///
/// Linear factors that are applied to the values of each band. Only the ratios
/// between the gains matter. A band with a gain of 0 is ignored. Negative gains
/// and NaN are treated as 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectralGains {
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}

impl SpectralGains {
    /// Equal gains that don't affect the colors
    pub const UNITY: Self = Self {
        low: 1.0,
        mid: 1.0,
        high: 1.0,
    };

    /// Calculate gains for music from the frequency response of a filter
    ///
    /// Compensates for the lower level of high frequencies in music.
    /// Considers the response of the filter for each band, including the input
    /// weighting.
    ///
    /// Balances the energy values of all bands for an average spectrum with a
    /// power density that decreases by 4.5 dB per octave between 30 Hz and
    /// 16 kHz. The spectra of individual tracks differ.
    ///
    /// Peak values need a lower gain for the high band than energy values.
    ///
    /// The high band ends at half the sample rate, if that is lower than 16 kHz.
    /// It then contains less energy and needs a higher gain.
    ///
    /// The gains of almost empty bands are limited to 30 dB above the lowest gain.
    #[must_use]
    pub fn for_filter(filter: &WaveformFilter) -> Self {
        let min_hz = MUSIC_MIN_FREQ_HZ;
        let max_hz = MUSIC_MAX_FREQ_HZ.min(filter.sample_rate_hz() / 2.0);
        // Integrate the power of each band over the logarithm of the frequency.
        // -4.5 dB per octave corresponds to a power density of f^-1.5 per Hz, i.e.
        // f^-0.5 per octave. The constant step size is omitted, because only the
        // ratios between the bands matter.
        let mut power = [0.0; 3];
        for i in 0..INTEGRATION_STEPS {
            let position = (f64::from(i) + 0.5) / f64::from(INTEGRATION_STEPS);
            let freq_hz = min_hz * (max_hz / min_hz).powf(position);
            let density = freq_hz.sqrt().recip();
            let Bands {
                all: _,
                low,
                mid,
                high,
            } = filter.power_response(freq_hz);
            for (power, response) in power.iter_mut().zip([low, mid, high]) {
                *power += response * density;
            }
        }
        let max_power = power.into_iter().fold(0.0, f64::max);
        let [low_gain, mid_gain, high_gain] =
            power.map(|power| (max_power / power).sqrt().min(MAX_RELATIVE_GAIN));
        #[expect(clippy::cast_possible_truncation)]
        Self {
            low: 1.0,
            mid: (mid_gain / low_gain) as f32,
            high: (high_gain / low_gain) as f32,
        }
    }

    /// Scale the strongest gain to 1.
    ///
    /// Prevents that applying the gains to huge values overflows.
    fn normalized(self) -> [f32; 3] {
        let Self { low, mid, high } = self;
        let gains = [low, mid, high].map(|gain| {
            // Also false for NaN
            if gain > 0.0 { gain.min(f32::MAX) } else { 0.0 }
        });
        let max = gains.into_iter().fold(0.0, f32::max);
        if max <= 0.0 {
            return [0.0; 3];
        }
        gains.map(|gain| gain / max)
    }
}

/// Configuration of [`blended_spectral_colors()`]
///
/// Suitable values depend on the filter. Use [`Self::for_filter()`] and replace
/// individual values as needed.
#[derive(Debug, Clone, PartialEq)]
pub struct SpectralColorConfig {
    pub palette: SpectralPalette,

    /// The gain of each frequency band
    ///
    /// The level of music usually decreases towards higher frequencies, i.e.
    /// the color of the low band would dominate. Use [`SpectralGains::for_filter()`]
    /// for compensating this or [`SpectralGains::UNITY`] for disabling the
    /// compensation.
    ///
    /// Only affects the colors, in contrast to
    /// [`InputWeighting`](crate::InputWeighting) that also affects the height
    /// of the waveform.
    pub gains: SpectralGains,

    /// The duration in seconds on each side for blending colors
    ///
    /// Independent of the resolution, i.e. the same configuration is suitable
    /// for both detailed and reduced waveforms.
    ///
    /// Disable blending with 0. Negative values and NaN are treated as 0.
    pub blend_secs: f64,

    /// How much of the white component is removed in the range `0..=1`
    ///
    /// Otherwise passages that cover all frequencies would appear almost white.
    ///
    /// Values out of range are clamped and NaN is treated as 0.
    pub white_reduction: f32,

    /// The strongest color component in the range `0..=1`
    ///
    /// Reduce the brightness for displaying waveforms on a bright background.
    ///
    /// Values out of range are clamped and NaN is treated as 0, i.e. black.
    pub brightness: f32,
}

impl SpectralColorConfig {
    /// Default for [`Self::blend_secs`], about 27 ms
    ///
    /// Covers 4 values on each side for 150 values per second:
    ///
    /// - Long enough to smooth the variations of the low band. Half a period of a
    ///   40 Hz tone takes 12.5 ms, but a single bin covers only 6.7 ms for 150 bins
    ///   per second.
    /// - Short enough to separate the colors of successive notes, e.g. of a kick
    ///   and the following hi-hat. A sixteenth note at 128 BPM takes 117 ms.
    ///
    /// Has no effect for less than about 19 values per second, e.g. for an
    /// overview of a whole track, where each value already covers a longer
    /// duration. Blending is then only a matter of taste.
    pub const DEFAULT_BLEND_SECS: f64 = 4.0 / 150.0;

    /// Create a configuration for the values of a filter
    ///
    /// Calculates [`Self::gains`] by [`SpectralGains::for_filter()`] and uses
    /// reasonable defaults for all values that don't depend on the filter.
    #[must_use]
    pub fn for_filter(filter: &WaveformFilter) -> Self {
        Self {
            palette: SpectralPalette::default(),
            gains: SpectralGains::for_filter(filter),
            blend_secs: Self::DEFAULT_BLEND_SECS,
            white_reduction: 0.8,
            brightness: 1.0,
        }
    }
}

/// The number of adjacent values on each side for blending colors
///
/// Returns 0 for invalid, i.e. negative or NaN arguments.
const fn blend_radius(blend_secs: f64, vals_per_sec: f64) -> usize {
    // The cast saturates and converts NaN to 0.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        (blend_secs * vals_per_sec).round() as usize
    }
}

/// Calculate smoothly blended sRGB colors
///
/// Pass the resolution as the number of values per second:
///
/// - One value per bin: [`WaveformFilter::bins_per_sec()`]
/// - Reduced number of bins, e.g. by [`downsample_bins()`](crate::downsample_bins):
///   The number of values divided by their total duration in seconds
///
/// Colors are not blended if the resolution is invalid, i.e. negative or NaN.
///
/// Returns a color for each value, i.e. for each column of the displayed
/// waveform. The color is `None` if there is only silence nearby, disregarding
/// bands with a gain of 0.
///
/// The color of each value is a mix of the palette colors according to the
/// squared values of the frequency bands after applying
/// [`SpectralColorConfig::gains`]. It is blended with the colors of
/// adjacent values. Both close and loud values ([`FilteredWaveformVal::all`])
/// contribute more. All calculations are done in linear color space to prevent
/// muddy transitions.
///
/// All colors have the same brightness, because the loudness is already visible
/// as the height of the waveform. Only a mix of black palette colors remains
/// black.
///
/// Values with non-finite components (NaN or infinite) or a negative
/// [`FilteredWaveformVal::all`] are treated as silence. Negative bands are
/// treated as 0.
#[must_use]
pub fn blended_spectral_colors(
    vals: impl IntoIterator<Item = impl Borrow<FilteredWaveformVal>>,
    vals_per_sec: f64,
    config: &SpectralColorConfig,
) -> Vec<Option<(f32, f32, f32)>> {
    let SpectralColorConfig {
        palette,
        gains,
        blend_secs,
        white_reduction,
        brightness,
    } = *config;
    let blend_radius = blend_radius(blend_secs, vals_per_sec);
    let gains = gains.normalized();
    let white_reduction = clamp_to_unit_range(white_reduction);
    let brightness = clamp_to_unit_range(brightness);
    let palette = [palette.low, palette.mid, palette.high].map(linear_from_srgb);
    // Explicit SIMD is not needed here and for blending below: The input has only
    // one value per displayed column. Even 9000 values take only about 1 ms with
    // a radius of 12, more than half of it for everything except blending.
    //
    // Uses `f64`, because the weighted sum of huge values would overflow `f32`.
    let weighted_colors = vals
        .into_iter()
        .map(|val| weighted_color(*val.borrow(), gains, &palette).unwrap_or_default())
        .collect::<Vec<_>>();
    // The weight of adjacent colors by distance, limited to those in range
    #[expect(clippy::cast_precision_loss)]
    let proximities = (0..weighted_colors.len().min(blend_radius.saturating_add(1)))
        .map(|distance| 1.0 - distance as f64 / (blend_radius as f64 + 1.0))
        .collect::<Vec<_>>();
    (0..weighted_colors.len())
        .map(|index| {
            let start = index.saturating_sub(blend_radius);
            let end = index
                .saturating_add(blend_radius)
                .saturating_add(1)
                .min(weighted_colors.len());
            let mut weight_sum = 0.0;
            let mut sum = [0.0; 3];
            for (other, color) in weighted_colors[start..end].iter().enumerate() {
                let proximity = proximities[index.abs_diff(start + other)];
                let WeightedColor { weight, components } = color;
                weight_sum += proximity * weight;
                for (sum, component) in sum.iter_mut().zip(components) {
                    *sum += proximity * component;
                }
            }
            if weight_sum <= 0.0 {
                // Only silence. The sum of the colors is not suitable for detecting
                // this, because the palette might contain black.
                return None;
            }
            let saturated = saturate(sum, white_reduction);
            let color = saturated.map(|component| srgb_from_linear(component) * brightness);
            Some(color.into())
        })
        .collect()
}

/// Limit a value to the range `0..=1`.
///
/// Returns 0 for NaN.
const fn clamp_to_unit_range(val: f32) -> f32 {
    if val.is_nan() {
        0.0
    } else {
        val.clamp(0.0, 1.0)
    }
}

/// A linear color that has been multiplied by its weight
///
/// The weight is 0 for silence.
#[derive(Debug, Clone, Copy, Default)]
struct WeightedColor {
    weight: f64,
    components: [f64; 3],
}

/// Mix the color of a value and weight it by the level of the unfiltered signal.
///
/// Returns `None` for silence and for invalid values, i.e. if any component is
/// non-finite or the level is negative. A single one of them would otherwise
/// corrupt all adjacent colors.
fn weighted_color(
    val: FilteredWaveformVal,
    gains: [f32; 3],
    palette: &[[f32; 3]; 3],
) -> Option<WeightedColor> {
    let FilteredWaveformVal {
        all,
        low,
        mid,
        high,
    } = val;
    if !all.is_finite() || all <= 0.0 {
        return None;
    }
    let weight = f64::from(all);
    let components =
        mix_bands([low, mid, high], gains, palette)?.map(|component| f64::from(component) * weight);
    Some(WeightedColor { weight, components })
}

/// Mix the linear colors of all bands according to their squared, amplified values.
///
/// Returns `None` for silence.
fn mix_bands(
    [low, mid, high]: [f32; 3],
    [low_gain, mid_gain, high_gain]: [f32; 3],
    palette: &[[f32; 3]; 3],
) -> Option<[f32; 3]> {
    let weights = relative_band_powers([low * low_gain, mid * mid_gain, high * high_gain])?;
    let weight_sum = weights.iter().sum::<f32>();
    let mut mixed = [0.0; 3];
    for (weight, color) in weights.iter().zip(palette) {
        for (mixed, component) in mixed.iter_mut().zip(color) {
            *mixed += weight / weight_sum * component;
        }
    }
    Some(mixed)
}

/// Reduce the white component and scale the strongest component to 1.
///
/// Black remains unchanged.
fn saturate(color: [f64; 3], white_reduction: f32) -> [f32; 3] {
    let max = color.into_iter().fold(0.0, f64::max);
    if max <= 0.0 {
        return [0.0; 3];
    }
    #[expect(clippy::cast_possible_truncation)]
    let color = color.map(|component| (component / max) as f32);
    let white = white_reduction * color.into_iter().fold(1.0, f32::min);
    if white >= 1.0 {
        // Perfectly white
        return color;
    }
    color.map(|component| (component - white) / (1.0 - white))
}

/// Components out of range are clamped and NaN is treated as 0.
///
/// <https://en.wikipedia.org/wiki/SRGB>
fn linear_from_srgb(color: (f32, f32, f32)) -> [f32; 3] {
    <[f32; 3]>::from(color).map(|component| {
        let component = clamp_to_unit_range(component);
        if component <= 0.040_45 {
            component / 12.92
        } else {
            ((component + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn srgb_from_linear(component: f32) -> f32 {
    if component <= 0.003_130_8 {
        component * 12.92
    } else {
        1.055 * component.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use crate::{
        FilteredWaveformBin, InputWeighting, ThreeBandFilterFreqConfig, WaveformFilterConfig,
        filter::tests::{SAMPLE_RATE_HZ, collect_bins, default_filter, new_filter},
        waveform::tests::assert_near_by,
    };

    use super::*;

    /// Resolution of the default filter
    const VALS_PER_SEC: f64 = 150.0;

    const UNMODIFIED: SpectralColorConfig = SpectralColorConfig {
        palette: SpectralPalette::SOFT,
        gains: SpectralGains::UNITY,
        blend_secs: 0.0,
        white_reduction: 0.0,
        brightness: 1.0,
    };

    /// Invalid values and the valid ones that they are replaced with
    const CLAMPED_TO_UNIT_RANGE: [(f32, f32); 5] = [
        (2.0, 1.0),
        (f32::INFINITY, 1.0),
        (-1.0, 0.0),
        (f32::NEG_INFINITY, 0.0),
        (f32::NAN, 0.0),
    ];

    /// Configuration for the default filter
    fn default_config() -> SpectralColorConfig {
        SpectralColorConfig::for_filter(&default_filter())
    }

    const fn val(low: f32, mid: f32, high: f32) -> FilteredWaveformVal {
        FilteredWaveformVal {
            all: 1.0,
            low,
            mid,
            high,
        }
    }

    fn color(val: FilteredWaveformVal, config: &SpectralColorConfig) -> Option<(f32, f32, f32)> {
        let colors = blended_spectral_colors([val], VALS_PER_SEC, config);
        assert_eq!(colors.len(), 1);
        colors[0]
    }

    fn assert_near(actual: Option<(f32, f32, f32)>, expected: (f32, f32, f32)) {
        let (red, green, blue) = actual.expect("color");
        for (actual, expected) in [(red, expected.0), (green, expected.1), (blue, expected.2)] {
            assert_near_by(actual, expected, 1e-3);
        }
    }

    #[test]
    fn colors_of_single_bands() {
        // Independent of the absolute values, even if they are tiny
        for level in [1.0, 0.1, 1e-30] {
            let SpectralPalette { low, mid: _, high } = SpectralPalette::SOFT;
            assert_near(color(val(level, 0.0, 0.0), &UNMODIFIED), low);
            assert_near(color(val(0.0, 0.0, level), &UNMODIFIED), high);
        }
    }

    #[test]
    fn mixed_colors() {
        let primary = SpectralColorConfig {
            palette: SpectralPalette::PRIMARY,
            ..UNMODIFIED
        };
        assert_near(color(val(0.5, 0.5, 0.0), &primary), (1.0, 1.0, 0.0));
        assert_near(color(val(0.5, 0.5, 0.5), &primary), (1.0, 1.0, 1.0));
        let darker = SpectralColorConfig {
            brightness: 0.5,
            ..primary
        };
        assert_near(color(val(0.5, 0.5, 0.0), &darker), (0.5, 0.5, 0.0));
    }

    const fn gains(low: f32, mid: f32, high: f32) -> SpectralColorConfig {
        SpectralColorConfig {
            gains: SpectralGains { low, mid, high },
            ..UNMODIFIED
        }
    }

    #[test]
    fn gains_compensate_for_spectral_tilt() {
        let weights = |gains: SpectralGains| {
            let palette = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            mix_bands([0.5, 0.25, 0.1], gains.normalized(), &palette).map(Into::into)
        };
        assert_near(weights(SpectralGains::UNITY), (0.775, 0.194, 0.031));
        assert_near(weights(default_config().gains), (0.500, 0.335, 0.165));
    }

    #[test]
    fn gains_for_default_filter() {
        let SpectralGains { low, mid, high } = default_config().gains;
        assert_near(Some((low, mid, high)), (1.0, 1.636, 2.873));
    }

    #[test]
    fn gains_for_custom_crossovers() {
        let gains = |input_weighting, low_mid_hz, mid_high_hz| {
            let filter = new_filter(
                SAMPLE_RATE_HZ,
                WaveformFilterConfig {
                    filter_freqs: ThreeBandFilterFreqConfig {
                        low_lp_hz: low_mid_hz,
                        low_hp_hz: low_mid_hz,
                        high_lp_hz: mid_high_hz,
                        high_hp_hz: mid_high_hz,
                    },
                    input_weighting,
                    ..Default::default()
                },
            );
            let SpectralGains { low, mid, high } = SpectralGains::for_filter(&filter);
            (low, mid, high)
        };
        assert_near(
            Some(gains(InputWeighting::Flat, 300.0, 4000.0)),
            (1.0, 1.855, 4.240),
        );
        // The slopes attenuate a narrow mid band.
        assert_near(
            Some(gains(InputWeighting::Flat, 500.0, 700.0)),
            (1.0, 6.859, 2.242),
        );
        // Extreme, but valid frequencies
        for (low_mid_hz, mid_high_hz) in [
            (20.0, 21.0),
            (20.0, 20_000.0),
            (500.0, 500.0f32.next_up()),
            (19_999.0, 20_000.0),
        ] {
            for input_weighting in [InputWeighting::Flat, InputWeighting::A] {
                let (low, mid, high) = gains(input_weighting, low_mid_hz, mid_high_hz);
                for gain in [low, mid, high] {
                    assert!(gain > 0.0, "{gain}");
                    assert!(f64::from(gain) <= MAX_RELATIVE_GAIN, "{gain}");
                }
            }
        }
    }

    #[test]
    fn gains_for_low_sample_rates() {
        let high_gain = |sample_rate_hz| {
            let filter = new_filter(sample_rate_hz, Default::default());
            SpectralGains::for_filter(&filter).high
        };
        // Almost not affected
        assert_near_by(high_gain(32_000.0), high_gain(96_000.0), 0.02);
        // The high band only covers 2 to 4 kHz.
        assert_near_by(high_gain(8000.0), 4.339, 1e-3);
        // Almost no high band, i.e. limited
        assert!((f64::from(high_gain(4001.0)) - MAX_RELATIVE_GAIN).abs() < 1e-3);
    }

    #[test]
    fn gains_balance_filtered_music() {
        // The power density decreases by 4.5 dB per octave, i.e. the amplitudes of
        // sine waves with logarithmic spacing decrease by 1.5 dB per octave.
        let sines = (0..=108)
            .map(|i| 30.0 * (f64::from(i) / 12.0).exp2())
            .filter(|freq_hz| *freq_hz < 16_000.0)
            .map(|freq_hz| (freq_hz, 0.1 * freq_hz.powf(-0.25)))
            .collect::<Vec<_>>();
        #[expect(clippy::cast_possible_truncation)]
        let samples = (0..88_200u32)
            .map(|index| {
                let secs = f64::from(index) / 44_100.0;
                sines
                    .iter()
                    .map(|(freq_hz, amplitude)| {
                        // Different phases prevent a huge initial peak.
                        amplitude * (TAU * freq_hz * secs + freq_hz).sin()
                    })
                    .sum::<f64>() as f32
            })
            .collect::<Vec<_>>();
        for input_weighting in [InputWeighting::Flat, InputWeighting::A] {
            let filter = new_filter(
                SAMPLE_RATE_HZ,
                WaveformFilterConfig {
                    input_weighting,
                    ..Default::default()
                },
            );
            let gains = SpectralGains::for_filter(&filter);
            let bins = collect_bins(filter, samples.iter().copied());
            let energy = FilteredWaveformBin::merge(&bins[bins.len() / 2..]).energy();
            let low = energy.low * gains.low;
            for amplified in [energy.mid * gains.mid, energy.high * gains.high] {
                assert!(
                    (amplified / low - 1.0).abs() < 0.03,
                    "{input_weighting:?}: {gains:?}, {energy:?}"
                );
            }
        }
    }

    #[test]
    fn gains_equal_amplified_bands() {
        let expected = color(val(0.5, 0.375, 0.3), &UNMODIFIED).unwrap();
        // Only the ratios matter.
        for scale in [1.0, 0.1, 1e30] {
            let config = gains(scale, 1.5 * scale, 3.0 * scale);
            assert_near(color(val(0.5, 0.25, 0.1), &config), expected);
        }
    }

    #[test]
    fn gains_do_not_affect_loudness() {
        // The contribution to adjacent colors only depends on the unfiltered signal.
        let vals = [val(0.5, 0.0, 0.0), val(0.0, 0.0, 0.5)];
        let blended = |config| {
            blended_spectral_colors(
                vals,
                VALS_PER_SEC,
                &SpectralColorConfig {
                    blend_secs: 2.0 / VALS_PER_SEC,
                    ..config
                },
            )
        };
        assert_eq!(blended(gains(1.0, 1.5, 3.0)), blended(UNMODIFIED));
    }

    #[test]
    fn extreme_and_invalid_gains() {
        let SpectralPalette { low, mid: _, high } = SpectralPalette::SOFT;
        // Ignored bands
        for gain in [0.0, -1.0, f32::NAN, f32::NEG_INFINITY] {
            assert_near(color(val(0.5, 0.0, 0.1), &gains(gain, 1.0, 1.0)), high);
            assert_eq!(color(val(0.5, 0.0, 0.0), &gains(gain, 1.0, 1.0)), None);
            assert_eq!(color(val(0.5, 0.2, 0.1), &gains(gain, gain, gain)), None);
        }
        // No overflow
        for gain in [3.0, f32::MAX, f32::INFINITY] {
            let config = gains(gain, 1.0, 1.0);
            assert_near(color(val(f32::MAX, 0.0, 0.0), &config), low);
        }
    }

    #[test]
    fn silence_has_no_color() {
        assert_eq!(color(Default::default(), &default_config()), None);
        assert_eq!(
            blended_spectral_colors(
                std::iter::empty::<FilteredWaveformVal>(),
                VALS_PER_SEC,
                &default_config()
            ),
            []
        );
    }

    #[test]
    fn black_is_not_silence() {
        const BLACK: (f32, f32, f32) = (0.0, 0.0, 0.0);
        let config = SpectralColorConfig {
            palette: SpectralPalette {
                low: BLACK,
                ..SpectralPalette::PRIMARY
            },
            ..default_config()
        };
        let (low, high) = (val(0.5, 0.0, 0.0), val(0.0, 0.0, 0.5));
        assert_eq!(color(low, &config), Some(BLACK));
        assert_eq!(color(Default::default(), &config), None);
        // Other bands and adjacent values are still visible.
        assert_near(color(val(0.5, 0.0, 0.1), &config), (0.0, 0.0, 1.0));
        for color in blended_spectral_colors([low, high], VALS_PER_SEC, &config) {
            assert_near(color, (0.0, 0.0, 1.0));
        }
    }

    #[test]
    fn white_reduction_increases_saturation() {
        let saturation = |white_reduction| {
            let config = SpectralColorConfig {
                white_reduction,
                ..UNMODIFIED
            };
            let (red, green, blue) = color(val(0.5, 0.4, 0.3), &config).unwrap();
            red.max(green).max(blue) - red.min(green).min(blue)
        };
        assert!(saturation(0.0) < saturation(0.5));
        assert!(saturation(0.5) < saturation(1.0));
        // White must not become black or NaN.
        assert_eq!(saturate([0.5; 3], 1.0), [1.0; 3]);
    }

    #[test]
    fn invalid_brightness_and_white_reduction() {
        let color = |white_reduction, brightness| {
            let config = SpectralColorConfig {
                white_reduction,
                brightness,
                ..UNMODIFIED
            };
            color(val(0.5, 0.4, 0.3), &config).unwrap()
        };
        for (invalid, valid) in CLAMPED_TO_UNIT_RANGE {
            assert_eq!(color(invalid, 1.0), color(valid, 1.0), "{invalid}");
            assert_eq!(color(0.0, invalid), color(0.0, valid), "{invalid}");
        }
    }

    #[test]
    fn invalid_palette_colors() {
        let color = |component| {
            let config = SpectralColorConfig {
                palette: SpectralPalette {
                    low: (0.5, component, 0.2),
                    ..SpectralPalette::SOFT
                },
                ..default_config()
            };
            color(val(0.5, 0.2, 0.1), &config).unwrap()
        };
        for (invalid, valid) in CLAMPED_TO_UNIT_RANGE {
            assert_eq!(color(invalid), color(valid), "{invalid}");
        }
    }

    #[test]
    fn adjacent_colors_are_blended() {
        let mut vals = vec![val(0.5, 0.0, 0.0); 20];
        vals.extend([val(0.0, 0.0, 0.5); 20]);
        let colors = blended_spectral_colors(&vals, VALS_PER_SEC, &default_config())
            .into_iter()
            .map(Option::unwrap)
            .collect::<Vec<_>>();
        assert_eq!(colors.len(), vals.len());
        // Not affected if farther away than the radius
        assert_near(Some(colors[0]), colors[15]);
        assert_near(Some(colors[39]), colors[24]);
        for [left, right] in colors.array_windows() {
            // Gradual transition from red to blue
            assert!(left.0 >= right.0 - 1e-3 && left.2 <= right.2 + 1e-3);
            // An abrupt transition would change by more than 0.9.
            assert!((left.0 - right.0).abs() < 0.4);
        }
    }

    #[test]
    fn non_finite_values_are_silence() {
        let valid = val(0.5, 0.2, 0.1);
        let config = default_config();
        let with_center =
            |center| blended_spectral_colors([valid, center, valid], VALS_PER_SEC, &config);
        let expected = with_center(FilteredWaveformVal::default());
        assert!(expected.iter().all(Option::is_some));
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for center in [
                val(invalid, invalid, invalid),
                val(invalid, 0.2, 0.1),
                val(0.5, invalid, 0.1),
                val(0.5, 0.2, invalid),
                FilteredWaveformVal {
                    all: invalid,
                    ..valid
                },
            ] {
                assert_eq!(with_center(center), expected, "{center:?}");
                assert_eq!(color(center, &UNMODIFIED), None, "{center:?}");
            }
        }
    }

    #[test]
    fn negative_levels_are_silence() {
        let valid = val(0.5, 0.0, 0.0);
        let config = default_config();
        let with_center =
            |center| blended_spectral_colors([valid, center, valid], VALS_PER_SEC, &config);
        let negative = FilteredWaveformVal {
            all: -0.5,
            ..val(0.0, 0.0, 0.5)
        };
        assert_eq!(
            with_center(negative),
            with_center(FilteredWaveformVal::default())
        );
        assert_eq!(color(negative, &config), None);
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        let extreme = FilteredWaveformVal {
            all: f32::MAX,
            ..val(f32::MAX, 0.0, 0.0)
        };
        let config = SpectralColorConfig {
            blend_secs: 12.0 / VALS_PER_SEC,
            ..UNMODIFIED
        };
        let SpectralPalette { low, mid: _, high } = SpectralPalette::SOFT;
        for color in blended_spectral_colors([extreme; 30], VALS_PER_SEC, &config) {
            assert_near(color, low);
        }
        // Quiet values that are out of range are not affected.
        let quiet = FilteredWaveformVal {
            all: 1e-30,
            ..val(0.0, 0.0, 1e-30)
        };
        let mut vals = vec![extreme; 20];
        vals.extend([quiet; 20]);
        let colors = blended_spectral_colors(&vals, VALS_PER_SEC, &config);
        assert_near(colors[0], low);
        assert_near(colors[39], high);
    }

    #[test]
    fn blend_radius_for_resolution() {
        for (vals_per_sec, expected) in [
            (300.0, 8),
            (150.0, 4),
            (75.0, 2),
            (19.0, 1),
            (18.0, 0),
            (0.0, 0),
            (-150.0, 0),
            (f64::NAN, 0),
            (f64::INFINITY, usize::MAX),
        ] {
            assert_eq!(
                blend_radius(SpectralColorConfig::DEFAULT_BLEND_SECS, vals_per_sec),
                expected,
                "{vals_per_sec}"
            );
        }
        for blend_secs in [0.0, -1.0, f64::NAN] {
            assert_eq!(blend_radius(blend_secs, VALS_PER_SEC), 0, "{blend_secs}");
        }
    }

    #[test]
    fn config_for_filter() {
        for (sample_rate_hz, bins_per_sec, expected_radius) in [
            (44_100.0, 150.0, 4),
            (44_100.0, 300.0, 8),
            // Limited to 125 bins per second
            (8000.0, 300.0, 3),
        ] {
            let filter = new_filter(
                sample_rate_hz,
                WaveformFilterConfig {
                    bins_per_sec,
                    input_weighting: InputWeighting::A,
                    ..Default::default()
                },
            );
            let config = SpectralColorConfig::for_filter(&filter);
            assert_eq!(config.gains, SpectralGains::for_filter(&filter));
            assert_eq!(
                blend_radius(config.blend_secs, filter.bins_per_sec()),
                expected_radius
            );
        }
    }

    #[test]
    fn huge_blend_radius() {
        let config = SpectralColorConfig {
            blend_secs: f64::INFINITY,
            ..default_config()
        };
        let colors = blended_spectral_colors([val(0.5, 0.0, 0.0); 3], VALS_PER_SEC, &config);
        assert!(colors.iter().all(Option::is_some));
    }
}

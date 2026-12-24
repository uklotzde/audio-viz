// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

//! Pleasant colors for displaying waveforms.

use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

use super::{FilteredWaveformVal, ThreeBandFilterFreqConfig, WaveformFilterConfig};

/// The color of each frequency band
///
/// All colors are sRGB (red, green, blue) with components in the range `0..=1`.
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
/// See also: [`SpectralGains::for_crossovers()`]
const MUSIC_MIN_FREQ_HZ: f32 = 30.0;
const MUSIC_MAX_FREQ_HZ: f32 = 16_000.0;

/// The duration that is covered by blending colors on each side
///
/// About 27 ms, i.e. 4 values for 150 values per second:
///
/// - Long enough to smooth the variations of the low band. A single bin
///   covers only 6.7 ms, but half a period of a 40 Hz tone takes 12.5 ms.
/// - Short enough to separate the colors of successive notes, e.g. of a kick
///   and the following hi-hat. A sixteenth note at 128 BPM takes 117 ms.
const BLEND_SECS: f64 = 4.0 / 150.0;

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

    /// Compensate for the lower level of high frequencies in music
    ///
    /// Rounded result of [`Self::for_crossovers()`] for the default crossover
    /// frequencies and common sample rates of at least 32 kHz. The same
    /// assumptions and limitations apply.
    pub const MUSIC: Self = Self {
        low: 1.0,
        mid: 1.5,
        high: 3.0,
    };

    /// Calculate gains for music from custom crossover frequencies
    ///
    /// Balances the energy values of all bands for an average spectrum with a
    /// power density that decreases by 4.5 dB per octave between 30 Hz and
    /// 16 kHz. The spectra of individual tracks differ.
    ///
    /// - Peak values need a lower gain for the high band than energy values.
    /// - The gains are not suitable for [`InputWeighting::A`](crate::InputWeighting::A),
    ///   which already attenuates the bass.
    ///
    /// The high band ends at half the sample rate, if that is lower than 16 kHz.
    /// It then contains less energy and needs a higher gain.
    ///
    /// Both the frequencies and the sample rate must be valid, see
    /// [`ThreeBandFilterFreqConfig`].
    #[must_use]
    pub fn for_crossovers(filter_freqs: &ThreeBandFilterFreqConfig, sample_rate_hz: f32) -> Self {
        let ThreeBandFilterFreqConfig {
            low_lp_hz,
            low_hp_hz,
            high_lp_hz,
            high_hp_hz,
        } = *filter_freqs;
        // -4.5 dB per octave corresponds to a power density of f^-1.5. The power
        // of a band is the integral of this density, except for a common factor.
        let power = |min_hz: f32, max_hz: f32| min_hz.sqrt().recip() - max_hz.sqrt().recip();
        // Each band covers at least one octave. Otherwise it would be (almost)
        // empty for extreme crossover frequencies, although the slopes of the
        // filters always pass some energy.
        let low = power(MUSIC_MIN_FREQ_HZ.min(low_lp_hz / 2.0), low_lp_hz);
        let mid_center_hz = (low_hp_hz * high_lp_hz).sqrt();
        let mid = power(
            low_hp_hz.min(mid_center_hz * FRAC_1_SQRT_2),
            high_lp_hz.max(mid_center_hz * SQRT_2),
        );
        let high_max_hz = MUSIC_MAX_FREQ_HZ
            .max(high_hp_hz * 2.0)
            .min(sample_rate_hz / 2.0);
        let high = power(high_hp_hz.min(high_max_hz / 2.0), high_max_hz);
        Self {
            low: 1.0,
            mid: (low / mid).sqrt(),
            high: (low / high).sqrt(),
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

impl Default for SpectralGains {
    fn default() -> Self {
        Self::MUSIC
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpectralColorConfig {
    pub palette: SpectralPalette,

    /// The gain of each frequency band
    ///
    /// The level of music usually decreases towards higher frequencies, i.e.
    /// the color of the low band would dominate. The default gains
    /// ([`SpectralGains::MUSIC`]) compensate for this. Use
    /// [`SpectralGains::for_crossovers()`] for custom crossover frequencies and
    /// sample rates lower than 32 kHz or
    /// [`SpectralGains::UNITY`] for disabling the compensation.
    ///
    /// The default gains are not suitable for
    /// [`InputWeighting::A`](crate::InputWeighting::A), which already attenuates
    /// the bass. The color of the high band would dominate. Use
    /// [`SpectralGains::UNITY`] or even lower gains for the mid and high bands.
    ///
    /// Only affects the colors, in contrast to
    /// [`InputWeighting`](crate::InputWeighting) that also affects the height
    /// of the waveform.
    pub gains: SpectralGains,

    /// The number of adjacent values on each side for blending colors
    ///
    /// Disable blending with 0.
    ///
    /// The default value of 4 is intended for displaying one value per column
    /// with the default of 150 bins per second. Use [`Self::blend_radius_for()`]
    /// for other resolutions.
    pub blend_radius: usize,

    /// How much of the white component is removed in the range `0..=1`
    ///
    /// Otherwise passages that cover all frequencies would appear almost white.
    pub white_reduction: f32,

    /// The strongest color component in the range `0..=1`
    ///
    /// Reduce the brightness for displaying waveforms on a bright background.
    pub brightness: f32,
}

impl SpectralColorConfig {
    pub const DEFAULT: Self = Self {
        palette: SpectralPalette::SOFT,
        gains: SpectralGains::MUSIC,
        blend_radius: Self::blend_radius_for(WaveformFilterConfig::DEFAULT.bins_per_sec as f64),
        white_reduction: 0.8,
        brightness: 1.0,
    };

    /// Calculate the [`Self::blend_radius`] for a different resolution
    ///
    /// The radius is a number of values and not a duration. The result covers
    /// about 27 ms on each side, independent of the resolution. This smooths the
    /// variations of the low band, but still separates the colors of successive
    /// notes.
    ///
    /// Pass the number of values per second that are used for calculating colors:
    ///
    /// - One value per bin: [`WaveformFilter::bins_per_sec()`](crate::WaveformFilter::bins_per_sec)
    /// - Reduced number of bins, e.g. by [`downsample_bins()`](crate::downsample_bins):
    ///   The number of values divided by their total duration in seconds
    ///
    /// Returns 0 for less than about 19 values per second, e.g. for an overview
    /// of a whole track, where each value already covers a longer duration.
    /// Blending is then only a matter of taste. Also returns 0 for invalid, i.e.
    /// negative or NaN values.
    #[must_use]
    pub const fn blend_radius_for(vals_per_sec: f64) -> usize {
        // The cast saturates and converts NaN to 0.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            (vals_per_sec * BLEND_SECS).round() as usize
        }
    }
}

impl Default for SpectralColorConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Calculate smoothly blended sRGB colors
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
/// as the height of the waveform.
///
/// Values with non-finite components (NaN or infinite) are treated as silence.
#[must_use]
pub fn blended_spectral_colors(
    vals: &[FilteredWaveformVal],
    config: &SpectralColorConfig,
) -> Vec<Option<(f32, f32, f32)>> {
    let SpectralColorConfig {
        palette,
        gains,
        blend_radius,
        white_reduction,
        brightness,
    } = config;
    let gains = gains.normalized();
    let palette = [palette.low, palette.mid, palette.high].map(linear_from_srgb);
    // Explicit SIMD is not needed here and for blending below: The input has only
    // one value per displayed column. Even 9000 values take only about 1 ms with
    // a radius of 12, more than half of it for everything except blending.
    //
    // Uses `f64`, because the weighted sum of huge values would overflow `f32`.
    let weighted_colors = vals
        .iter()
        .map(|val| {
            // A single non-finite value would erase all adjacent colors.
            if !val.into_array().into_iter().all(f32::is_finite) {
                return [0.0; 3];
            }
            mix_bands(*val, gains, &palette)
                .map(|component| f64::from(component) * f64::from(val.all))
        })
        .collect::<Vec<_>>();
    // The weight of adjacent colors by distance, limited to those in range
    #[expect(clippy::cast_precision_loss)]
    let proximities = (0..vals.len().min(blend_radius.saturating_add(1)))
        .map(|distance| 1.0 - distance as f64 / (*blend_radius as f64 + 1.0))
        .collect::<Vec<_>>();
    (0..vals.len())
        .map(|index| {
            let start = index.saturating_sub(*blend_radius);
            let end = index
                .saturating_add(*blend_radius)
                .saturating_add(1)
                .min(vals.len());
            let mut sum = [0.0; 3];
            for (other, color) in weighted_colors[start..end].iter().enumerate() {
                let proximity = proximities[index.abs_diff(start + other)];
                for (sum, component) in sum.iter_mut().zip(color) {
                    *sum += proximity * component;
                }
            }
            let saturated = saturate(sum, white_reduction.clamp(0.0, 1.0))?;
            let color = saturated.map(|component| srgb_from_linear(component) * brightness);
            Some(color.into())
        })
        .collect()
}

/// Mix the linear colors of all bands according to their squared, amplified values.
///
/// Returns black for silence.
fn mix_bands(
    val: FilteredWaveformVal,
    [low_gain, mid_gain, high_gain]: [f32; 3],
    palette: &[[f32; 3]; 3],
) -> [f32; 3] {
    let amplified = FilteredWaveformVal {
        all: val.all,
        low: val.low * low_gain,
        mid: val.mid * mid_gain,
        high: val.high * high_gain,
    };
    let Some(weights) = amplified.relative_band_powers() else {
        return [0.0; 3];
    };
    let weight_sum = weights.iter().sum::<f32>();
    let mut mixed = [0.0; 3];
    for (weight, color) in weights.iter().zip(palette) {
        for (mixed, component) in mixed.iter_mut().zip(color) {
            *mixed += weight / weight_sum * component;
        }
    }
    mixed
}

/// Reduce the white component and scale the strongest component to 1.
///
/// Returns `None` for black.
fn saturate(color: [f64; 3], white_reduction: f32) -> Option<[f32; 3]> {
    let max = color.into_iter().fold(0.0, f64::max);
    if max <= 0.0 {
        return None;
    }
    #[expect(clippy::cast_possible_truncation)]
    let color = color.map(|component| (component / max) as f32);
    let white = white_reduction * color.into_iter().fold(1.0, f32::min);
    if white >= 1.0 {
        // Perfectly white
        return Some(color);
    }
    Some(color.map(|component| (component - white) / (1.0 - white)))
}

/// <https://en.wikipedia.org/wiki/SRGB>
fn linear_from_srgb(color: (f32, f32, f32)) -> [f32; 3] {
    <[f32; 3]>::from(color).map(|component| {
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
    use crate::WaveformFilter;

    use super::*;

    const UNMODIFIED: SpectralColorConfig = SpectralColorConfig {
        palette: SpectralPalette::SOFT,
        gains: SpectralGains::UNITY,
        blend_radius: 0,
        white_reduction: 0.0,
        brightness: 1.0,
    };

    const fn val(low: f32, mid: f32, high: f32) -> FilteredWaveformVal {
        FilteredWaveformVal {
            all: 1.0,
            low,
            mid,
            high,
        }
    }

    fn color(val: FilteredWaveformVal, config: &SpectralColorConfig) -> Option<(f32, f32, f32)> {
        let colors = blended_spectral_colors(&[val], config);
        assert_eq!(colors.len(), 1);
        colors[0]
    }

    fn assert_near(actual: Option<(f32, f32, f32)>, expected: (f32, f32, f32)) {
        let (red, green, blue) = actual.expect("color");
        for (actual, expected) in [(red, expected.0), (green, expected.1), (blue, expected.2)] {
            assert!((actual - expected).abs() < 1e-3, "{actual} <> {expected}");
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
            let [low, mid, high] = mix_bands(val(0.5, 0.25, 0.1), gains.normalized(), &palette);
            Some((low, mid, high))
        };
        assert_near(weights(SpectralGains::UNITY), (0.775, 0.194, 0.031));
        assert_near(weights(SpectralGains::MUSIC), (0.520, 0.293, 0.187));
    }

    #[test]
    fn default_gains_match_default_crossovers() {
        let SpectralGains { low, mid, high } =
            SpectralGains::for_crossovers(&ThreeBandFilterFreqConfig::DEFAULT, 44_100.0);
        for (calculated, rounded) in [
            (low, SpectralGains::MUSIC.low),
            (mid, SpectralGains::MUSIC.mid),
            (high, SpectralGains::MUSIC.high),
        ] {
            assert!(
                (calculated / rounded - 1.0).abs() < 0.1,
                "{calculated} <> {rounded}"
            );
        }
    }

    #[test]
    fn gains_for_custom_crossovers() {
        let gains = |low_mid_hz, mid_high_hz| {
            SpectralGains::for_crossovers(
                &ThreeBandFilterFreqConfig {
                    low_lp_hz: low_mid_hz,
                    low_hp_hz: low_mid_hz,
                    high_lp_hz: mid_high_hz,
                    high_hp_hz: mid_high_hz,
                },
                44_100.0,
            )
        };
        let SpectralGains { low, mid, high } = gains(300.0, 4000.0);
        assert_near(Some((low, mid, high)), (1.0, 1.725, 3.974));
        // Extreme, but valid frequencies
        for (low_mid_hz, mid_high_hz) in [
            (20.0, 21.0),
            (20.0, 20_000.0),
            (500.0, 500.0f32.next_up()),
            (19_999.0, 20_000.0),
        ] {
            let SpectralGains { low, mid, high } = gains(low_mid_hz, mid_high_hz);
            for gain in [low, mid, high] {
                assert!(gain.is_finite() && gain > 0.0, "{gain}");
            }
        }
    }

    #[test]
    fn gains_for_low_sample_rates() {
        let high_gain = |sample_rate_hz| {
            SpectralGains::for_crossovers(&ThreeBandFilterFreqConfig::DEFAULT, sample_rate_hz).high
        };
        // Not affected
        assert!((high_gain(32_000.0) - high_gain(96_000.0)).abs() < 1e-3);
        // The high band only covers 2 to 4 kHz.
        assert!((high_gain(8000.0) - 4.133).abs() < 1e-3);
        // Almost no high band
        let high_gain = high_gain(4001.0);
        assert!(high_gain > 1.0 && high_gain < 5.0, "{high_gain}");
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
                &vals,
                &SpectralColorConfig {
                    blend_radius: 2,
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
        assert_eq!(color(Default::default(), &Default::default()), None);
        assert_eq!(blended_spectral_colors(&[], &Default::default()), []);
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
        assert_eq!(saturate([0.5; 3], 1.0), Some([1.0; 3]));
    }

    #[test]
    fn adjacent_colors_are_blended() {
        let mut vals = vec![val(0.5, 0.0, 0.0); 20];
        vals.extend([val(0.0, 0.0, 0.5); 20]);
        let colors = blended_spectral_colors(&vals, &Default::default())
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
        let with_center = |center| {
            blended_spectral_colors(&[valid, center, valid], &SpectralColorConfig::DEFAULT)
        };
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
    fn extreme_values_do_not_overflow() {
        let extreme = FilteredWaveformVal {
            all: f32::MAX,
            ..val(f32::MAX, 0.0, 0.0)
        };
        let config = SpectralColorConfig {
            blend_radius: 12,
            ..UNMODIFIED
        };
        let SpectralPalette { low, mid: _, high } = SpectralPalette::SOFT;
        for color in blended_spectral_colors(&[extreme; 30], &config) {
            assert_near(color, low);
        }
        // Quiet values that are out of range are not affected.
        let quiet = FilteredWaveformVal {
            all: 1e-30,
            ..val(0.0, 0.0, 1e-30)
        };
        let mut vals = vec![extreme; 20];
        vals.extend([quiet; 20]);
        let colors = blended_spectral_colors(&vals, &config);
        assert_near(colors[0], low);
        assert_near(colors[39], high);
    }

    #[test]
    fn blend_radius_for_resolution() {
        assert_eq!(SpectralColorConfig::DEFAULT.blend_radius, 4);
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
                SpectralColorConfig::blend_radius_for(vals_per_sec),
                expected,
                "{vals_per_sec}"
            );
        }
        let filter = WaveformFilter::default();
        assert_eq!(
            SpectralColorConfig::blend_radius_for(filter.bins_per_sec()),
            SpectralColorConfig::DEFAULT.blend_radius
        );
    }

    #[test]
    fn huge_blend_radius() {
        let config = SpectralColorConfig {
            blend_radius: usize::MAX,
            ..Default::default()
        };
        let colors = blended_spectral_colors(&[val(0.5, 0.0, 0.0); 3], &config);
        assert!(colors.iter().all(Option::is_some));
    }
}

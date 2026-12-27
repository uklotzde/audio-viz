// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

use std::f64::consts::{PI, TAU};

use biquad::Coefficients;

/// Shaping of the input signal
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum InputWeighting {
    /// Use the input signal as is.
    ///
    /// This is the default, because weighting would nearly erase the kicks
    /// that are essential for navigating within a track.
    #[default]
    Flat,

    /// A-weighting according to IEC 61672-1
    ///
    /// Approximates the perceived loudness at low levels, i.e. the inverse
    /// ISO 226 equal-loudness-level contour at 40 phons.
    ///
    /// Only use this for displaying the perceived loudness. It attenuates low
    /// frequencies strongly, e.g. by 30 dB at 50 Hz. Kicks nearly vanish from
    /// the height of the waveform.
    ///
    /// The gains calculated by
    /// [`SpectralColorConfig::for_filter()`](crate::SpectralColorConfig::for_filter)
    /// compensate for this, but only for the colors. Kicks also nearly vanish from
    /// the colors with [`SpectralGains::UNITY`](crate::SpectralGains::UNITY).
    ///
    /// Requires a sample rate greater than 2000 Hz.
    A,
}

impl InputWeighting {
    /// Highest frequency that must be lower than half the sample rate
    ///
    /// 0 if there is no such restriction.
    pub(crate) const fn max_freq_hz(self) -> f64 {
        match self {
            Self::Flat => 0.0,
            // The gain is normalized at this frequency.
            Self::A => REFERENCE_HZ,
        }
    }

    /// Cascaded filter sections for shaping the input signal
    ///
    /// Empty if the signal is not affected. The sample rate must have been
    /// validated.
    pub(crate) fn sections(self, sample_rate_hz: f64) -> Vec<Coefficients<f64>> {
        match self {
            Self::Flat => vec![],
            Self::A => a_weighting(sample_rate_hz),
        }
    }
}

/// Pole frequencies of the A-weighting curve
const POLE_1_HZ: f64 = 20.598_997;
const POLE_2_HZ: f64 = 107.652_65;
const POLE_3_HZ: f64 = 737.862_23;
const POLE_4_HZ: f64 = 12_194.217;

/// The gain is 0 dB at this frequency.
const REFERENCE_HZ: f64 = 1000.0;

fn a_weighting(sample_rate_hz: f64) -> Vec<Coefficients<f64>> {
    // The analog filter has 4 zeros at 0 Hz, 2 poles each at `POLE_1_HZ` and
    // `POLE_4_HZ`, and a single pole each at `POLE_2_HZ` and `POLE_3_HZ`.
    //
    // The bilinear transform is unsuitable, because it distorts the magnitude when
    // approaching the Nyquist frequency and cannot represent poles above it. This
    // also affects much lower frequencies. Match the magnitude instead.
    let high_pass_pole = |freq_hz: f64| matched_high_pass_pole(freq_hz / sample_rate_hz);
    // 2nd-order section with a double zero
    let section = |zero: f64, pole_a: f64, pole_b: f64| {
        let coefficients = Coefficients {
            a1: -(pole_a + pole_b),
            a2: pole_a * pole_b,
            b0: 1.0,
            b1: -2.0 * zero,
            b2: zero * zero,
        };
        let gain = magnitude(&coefficients, REFERENCE_HZ / sample_rate_hz).recip();
        Coefficients {
            b0: coefficients.b0 * gain,
            b1: coefficients.b1 * gain,
            b2: coefficients.b2 * gain,
            ..coefficients
        }
    };
    let (low_pass_zero, low_pass_pole) = matched_low_pass(POLE_4_HZ / sample_rate_hz);
    vec![
        section(1.0, high_pass_pole(POLE_1_HZ), high_pass_pole(POLE_1_HZ)),
        section(1.0, high_pass_pole(POLE_2_HZ), high_pass_pole(POLE_3_HZ)),
        section(low_pass_zero, low_pass_pole, low_pass_pole),
    ]
}

/// Pole of a digital 1st-order high-pass filter with a zero at DC
///
/// Except for a constant gain, the magnitude of the frequency response equals
/// that of the analog filter at the Nyquist frequency and when approaching DC.
/// The cutoff frequency is relative to the sample rate.
fn matched_high_pass_pole(cutoff_freq: f64) -> f64 {
    // The power response is `c * x / (1 + a * x)` with `x = sin(PI * freq)^2`. The
    // slope at DC determines `c`. Solve this for `a` with `x = 1` (Nyquist).
    let c = (PI * cutoff_freq).powi(2).recip();
    let nyquist = (1.0 + (2.0 * cutoff_freq).powi(2)).recip();
    matched_root(c / nyquist)
}

/// Zero and pole of a digital 1st-order low-pass filter
///
/// The magnitude of the frequency response equals that of the analog filter at
/// DC, at half the Nyquist frequency, and at the Nyquist frequency. The cutoff
/// frequency is relative to the sample rate and might exceed the Nyquist
/// frequency.
fn matched_low_pass(cutoff_freq: f64) -> (f64, f64) {
    // The power response of a digital 1st-order filter with unity gain at DC is
    // `(1 + b * x) / (1 + a * x)` with `x = sin(PI * freq)^2`. Solve this for `a`
    // and `b` with `x = 1/2` (half Nyquist) and `x = 1` (Nyquist).
    let analog_power = |freq: f64| (1.0 + (freq / cutoff_freq).powi(2)).recip();
    let half_nyquist = analog_power(0.25);
    let nyquist = analog_power(0.5);
    let a_plus_1 = (1.0 - half_nyquist) / (half_nyquist - nyquist);
    let b_plus_1 = nyquist * a_plus_1;
    (matched_root(b_plus_1), matched_root(a_plus_1))
}

/// The root `r` of `1 - r / z` with the squared magnitude `1 + a * x`
///
/// Except for a constant gain, with `x = sin(PI * freq)^2`. The argument
/// `a + 1` must be positive. The magnitude of the root is then less than 1.
fn matched_root(a_plus_1: f64) -> f64 {
    let sqrt = a_plus_1.sqrt();
    (sqrt - 1.0) / (sqrt + 1.0)
}

/// The factor by which cascaded filter sections change the power of a frequency
///
/// The frequency is relative to the sample rate.
pub(crate) fn power_response(sections: &[Coefficients<f64>], freq: f64) -> f64 {
    sections
        .iter()
        .map(|section| magnitude(section, freq).powi(2))
        .product()
}

/// Magnitude of the frequency response
///
/// The frequency is relative to the sample rate.
fn magnitude(coefficients: &Coefficients<f64>, freq: f64) -> f64 {
    let Coefficients { a1, a2, b0, b1, b2 } = *coefficients;
    let (sin1, cos1) = (TAU * freq).sin_cos();
    let (sin2, cos2) = (2.0 * TAU * freq).sin_cos();
    let numerator = (b0 + b1 * cos1 + b2 * cos2).hypot(b1 * sin1 + b2 * sin2);
    let denominator = (1.0 + a1 * cos1 + a2 * cos2).hypot(a1 * sin1 + a2 * sin2);
    numerator / denominator
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_db(sample_rate_hz: f64, freq_hz: f64) -> f64 {
        10.0 * power_response(&a_weighting(sample_rate_hz), freq_hz / sample_rate_hz).log10()
    }

    #[test]
    fn a_weighting_matches_the_standard() {
        for (freq_hz, expected_db, tolerance_db) in [
            (31.5, -39.4, 0.2),
            (63.0, -26.2, 0.2),
            (125.0, -16.1, 0.2),
            (250.0, -8.6, 0.2),
            (500.0, -3.2, 0.2),
            (1000.0, 0.0, 0.01),
            (2000.0, 1.2, 0.2),
            (4000.0, 1.0, 0.5),
            (8000.0, -1.1, 1.0),
            (10_000.0, -2.5, 1.0),
            (16_000.0, -6.6, 1.2),
            (20_000.0, -9.3, 1.2),
        ] {
            for sample_rate_hz in [
                2000.1, 3000.0, 4000.0, 8000.0, 11_025.0, 16_000.0, 22_050.0, 24_400.0, 32_000.0,
                44_100.0, 48_000.0, 96_000.0, 192_000.0,
            ] {
                if freq_hz >= sample_rate_hz / 2.0 {
                    continue;
                }
                // Matching the magnitude is less accurate for very low sample rates.
                let tolerance_db = if sample_rate_hz < 8000.0 {
                    f64::max(tolerance_db, 0.5)
                } else {
                    tolerance_db
                };
                let actual_db = gain_db(sample_rate_hz, freq_hz);
                assert!(
                    (actual_db - expected_db).abs() <= tolerance_db,
                    "{sample_rate_hz} Hz, {freq_hz} Hz: {actual_db} <> {expected_db}"
                );
            }
        }
    }

    #[test]
    fn a_weighting_is_stable_for_low_sample_rates() {
        for sample_rate_hz in [2000.1, 3201.0, 8000.0, 22_050.0, 24_388.434, 24_400.0] {
            for section in a_weighting(sample_rate_hz) {
                // Stability triangle
                assert!(section.a2.abs() < 1.0);
                assert!(section.a1.abs() < 1.0 + section.a2);
            }
            assert!(gain_db(sample_rate_hz, 1000.0).abs() < 1e-6);
        }
    }
}

// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

use std::f64::consts::{PI, TAU};

use biquad::{Coefficients, DirectForm2Transposed};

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
    /// High frequencies are attenuated too much when approaching half the
    /// sample rate.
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
            // Higher than all poles that are not omitted for low sample rates
            Self::A => REFERENCE_HZ,
        }
    }

    /// Cascaded filter sections, empty if the signal is not affected
    fn sections(self, sample_rate_hz: f64) -> Vec<Coefficients<f64>> {
        match self {
            Self::Flat => vec![],
            Self::A => a_weighting(sample_rate_hz),
        }
    }

    /// The factor by which the power of a frequency in Hz is changed
    ///
    /// The sample rate must be valid.
    pub(crate) fn power_response(self, sample_rate_hz: f64) -> impl Fn(f64) -> f64 {
        let sections = self.sections(sample_rate_hz);
        move |freq_hz| {
            sections
                .iter()
                .map(|section| magnitude(section, freq_hz / sample_rate_hz).powi(2))
                .product()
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

/// Cascaded filters for shaping the input signal.
///
/// The sample rate must have been validated.
pub(crate) fn new_weighting_filters(
    weighting: InputWeighting,
    sample_rate_hz: f64,
) -> Vec<DirectForm2Transposed<f64>> {
    weighting
        .sections(sample_rate_hz)
        .into_iter()
        .map(DirectForm2Transposed::new)
        .collect()
}

fn a_weighting(sample_rate_hz: f64) -> Vec<Coefficients<f64>> {
    // Bilinear transform with pre-warping of each pole. The analog filter has
    // 4 zeros at 0 Hz, 2 poles each at `POLE_1_HZ` and `POLE_4_HZ`, and a single
    // pole each at `POLE_2_HZ` and `POLE_3_HZ`.
    let pole = |freq_hz: f64| {
        let k = (PI * freq_hz / sample_rate_hz).tan();
        (1.0 - k) / (1.0 + k)
    };
    // 2nd-order section with a double zero at either 1 (DC) or -1 (Nyquist)
    let section = |zero: f64, pole_a: f64, pole_b: f64| {
        let coefficients = Coefficients {
            a1: -(pole_a + pole_b),
            a2: pole_a * pole_b,
            b0: 1.0,
            b1: -2.0 * zero,
            b2: 1.0,
        };
        let gain = magnitude(&coefficients, REFERENCE_HZ / sample_rate_hz).recip();
        Coefficients {
            b0: coefficients.b0 * gain,
            b1: coefficients.b1 * gain,
            b2: coefficients.b2 * gain,
            ..coefficients
        }
    };
    let mut sections = vec![
        section(1.0, pole(POLE_1_HZ), pole(POLE_1_HZ)),
        section(1.0, pole(POLE_2_HZ), pole(POLE_3_HZ)),
    ];
    // Poles above the Nyquist frequency cannot be represented. Omitting them
    // only has a minor effect on the remaining, lower frequencies.
    if POLE_4_HZ < sample_rate_hz / 2.0 {
        sections.push(section(-1.0, pole(POLE_4_HZ), pole(POLE_4_HZ)));
    }
    sections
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
        10.0 * InputWeighting::A.power_response(sample_rate_hz)(freq_hz).log10()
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
        ] {
            for sample_rate_hz in [44_100.0, 48_000.0, 96_000.0] {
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

// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

//! Frequency response of digital filters.

use std::f64::consts::TAU;

use biquad::Coefficients;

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
pub(crate) fn magnitude(coefficients: &Coefficients<f64>, freq: f64) -> f64 {
    let Coefficients { a1, a2, b0, b1, b2 } = *coefficients;
    let (sin1, cos1) = (TAU * freq).sin_cos();
    let (sin2, cos2) = (2.0 * TAU * freq).sin_cos();
    let numerator = (b0 + b1 * cos1 + b2 * cos2).hypot(b1 * sin1 + b2 * sin2);
    let denominator = (1.0 + a1 * cos1 + a2 * cos2).hypot(a1 * sin1 + a2 * sin2);
    numerator / denominator
}

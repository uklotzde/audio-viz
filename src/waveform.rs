// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

use super::Bands;

/// 8-bit value for storing waveforms
///
/// Maps the range `0..=1` linearly to `0..=255`. The resolution is too low
/// for quiet signals. Do all calculations with `f32` values instead.
#[derive(Debug, Clone, Copy, Eq, PartialEq, PartialOrd, Ord, Default)]
#[repr(transparent)]
pub struct PackedWaveformVal(pub u8);

impl PackedWaveformVal {
    /// Values outside of the range `0..=1` are clamped and NaN becomes 0.
    #[must_use]
    pub fn from_f32(val: f32) -> Self {
        // The cast saturates and converts NaN to 0.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Self((val * 256.0) as u8)
    }

    #[must_use]
    pub fn to_f32(self) -> f32 {
        f32::from(self.0) / f32::from(u8::MAX)
    }
}

/// Either the peak or the energy values of a [`FilteredWaveformBin`]
pub type FilteredWaveformVal = Bands<f32>;

impl FilteredWaveformVal {
    /// Squared values of the low, mid, and high band, relative to the strongest band
    ///
    /// Returns `None` for silence. Non-finite bands (NaN or infinite) are treated
    /// as silence of all bands and negative bands as 0.
    #[must_use]
    pub(crate) fn relative_band_powers(self) -> Option<[f32; 3]> {
        let Self {
            all: _,
            low,
            mid,
            high,
        } = self;
        let bands = [low, mid, high];
        if !bands.into_iter().all(f32::is_finite) {
            return None;
        }
        let max = low.max(mid).max(high);
        if max <= 0.0 {
            return None;
        }
        // Scale by the maximum first, because squaring tiny values would underflow.
        Some(bands.map(|band| (band.max(0.0) / max).powi(2)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WaveformBin {
    /// Absolute peak value
    ///
    /// Not negative and nominally in the range `0..=1`. Exceeds 1 if the
    /// signal does, before or after filtering.
    pub peak: f32,

    /// Scaled RMS value
    ///
    /// Not negative and nominally in the range `0..=1`, where 1 corresponds to
    /// a full-scale sine wave. Exceeds 1 for very loud and dense signals.
    pub energy: f32,
}

impl WaveformBin {
    /// Replace non-finite values (NaN or infinite) with 0.
    #[must_use]
    pub(crate) fn non_finite_to_silence(self) -> Self {
        let finite_or_zero = |val: f32| if val.is_finite() { val } else { 0.0 };
        let Self { peak, energy } = self;
        Self {
            peak: finite_or_zero(peak),
            energy: finite_or_zero(energy),
        }
    }
}

/// Peak and energy values of a single window
///
/// Values might exceed 1. Either use [`normalize_bins()`](crate::normalize_bins)
/// or clamp them before displaying.
pub type FilteredWaveformBin = Bands<WaveformBin>;

impl FilteredWaveformBin {
    /// Peak values
    #[must_use]
    pub const fn peak(&self) -> FilteredWaveformVal {
        Bands {
            all: self.all.peak,
            low: self.low.peak,
            mid: self.mid.peak,
            high: self.high.peak,
        }
    }

    /// Scaled RMS values
    #[must_use]
    pub const fn energy(&self) -> FilteredWaveformVal {
        Bands {
            all: self.all.energy,
            low: self.low.energy,
            mid: self.mid.energy,
            high: self.high.energy,
        }
    }

    /// Flatness of the power spectrum in the range `0..=1`
    ///
    /// The ratio of the geometric and the arithmetic mean of the power in each
    /// band, i.e. of the squared energy values.
    ///
    /// Returns 1 for silence. Bins with non-finite energy values (NaN or infinite)
    /// in any band are treated as silence.
    ///
    /// <https://en.wikipedia.org/wiki/Spectral_flatness>
    #[must_use]
    pub fn spectral_flatness(&self) -> f32 {
        let Some([low, mid, high]) = self.energy().relative_band_powers() else {
            // Perfectly flat spectrum.
            return 1.0;
        };
        let arithmetic_mean = (low + mid + high) / 3.0;
        let geometric_mean = low.cbrt() * mid.cbrt() * high.cbrt();
        debug_assert!(geometric_mean >= 0.0);
        geometric_mean / arithmetic_mean
    }

    /// Merge multiple bins into a single bin
    ///
    /// The result contains the maximum of the peak values and the root mean
    /// square of the energy values. All bins are supposed to cover the same
    /// number of samples. Returns an empty bin if the slice is empty.
    ///
    /// Non-finite values (NaN or infinite) are treated as silence.
    #[must_use]
    pub fn merge(bins: &[Self]) -> Self {
        let merge_band = |band: fn(&Self) -> WaveformBin| merge_band(bins.iter().map(band));
        Self {
            all: merge_band(|bin| bin.all),
            low: merge_band(|bin| bin.low),
            mid: merge_band(|bin| bin.mid),
            high: merge_band(|bin| bin.high),
        }
    }
}

fn merge_band(bins: impl ExactSizeIterator<Item = WaveformBin>) -> WaveformBin {
    if bins.len() == 0 {
        return Default::default();
    }
    #[expect(clippy::cast_precision_loss)]
    let count = bins.len() as f64;
    let (max_peak, sum) = bins.map(WaveformBin::non_finite_to_silence).fold(
        (0.0f32, 0.0),
        |(max_peak, sum), WaveformBin { peak, energy }| {
            let energy = f64::from(energy);
            (max_peak.max(peak), sum + energy * energy)
        },
    );
    #[expect(clippy::cast_possible_truncation)]
    let energy = (sum / count).sqrt() as f32;
    WaveformBin {
        peak: max_peak,
        energy,
    }
}

/// Compact representation of [`WaveformBin`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PackedWaveformBin {
    pub peak: PackedWaveformVal,
    pub energy: PackedWaveformVal,
}

impl From<WaveformBin> for PackedWaveformBin {
    fn from(from: WaveformBin) -> Self {
        let WaveformBin { peak, energy } = from;
        Self {
            peak: PackedWaveformVal::from_f32(peak),
            energy: PackedWaveformVal::from_f32(energy),
        }
    }
}

impl From<PackedWaveformBin> for WaveformBin {
    fn from(from: PackedWaveformBin) -> Self {
        let PackedWaveformBin { peak, energy } = from;
        Self {
            peak: peak.to_f32(),
            energy: energy.to_f32(),
        }
    }
}

/// Compact representation of [`FilteredWaveformBin`] for storage
///
/// Only consumes 64 bits. The conversion is lossy and values greater than 1 are
/// clamped. Use [`normalize_bins()`](crate::normalize_bins) beforehand to
/// preserve them.
pub type PackedFilteredWaveformBin = Bands<PackedWaveformBin>;

impl From<FilteredWaveformBin> for PackedFilteredWaveformBin {
    fn from(from: FilteredWaveformBin) -> Self {
        from.map(Into::into)
    }
}

impl From<PackedFilteredWaveformBin> for FilteredWaveformBin {
    fn from(from: PackedFilteredWaveformBin) -> Self {
        from.map(Into::into)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{
        Bands, FilteredWaveformBin, PackedFilteredWaveformBin, PackedWaveformVal, WaveformBin,
    };

    /// A bin with different values in each band
    pub(crate) fn scaled_bin(peak: f32, energy: f32) -> FilteredWaveformBin {
        Bands {
            all: 1.0,
            low: 0.75,
            mid: 0.5,
            high: 0.25,
        }
        .map(|factor| WaveformBin {
            peak: peak * factor,
            energy: energy * factor,
        })
    }

    pub(crate) fn assert_near(actual: f32, expected: f32) {
        assert_near_by(actual, expected, 1e-6);
    }

    pub(crate) fn assert_near_by(actual: f32, expected: f32, tolerance: f32) {
        assert!(
            (actual - expected).abs() < tolerance,
            "{actual} <> {expected}"
        );
    }

    pub(crate) fn assert_bin_near(actual: FilteredWaveformBin, expected: FilteredWaveformBin) {
        for (actual, expected) in actual.into_array().into_iter().zip(expected.into_array()) {
            assert_near(actual.peak, expected.peak);
            assert_near(actual.energy, expected.energy);
        }
    }

    #[test]
    fn waveform_val_from_f32() {
        assert_eq!(PackedWaveformVal::from_f32(0.0), PackedWaveformVal(0));
        assert_eq!(PackedWaveformVal::from_f32(0.25), PackedWaveformVal(64));
        assert_eq!(PackedWaveformVal::from_f32(0.5), PackedWaveformVal(128));
        assert_eq!(PackedWaveformVal::from_f32(0.75), PackedWaveformVal(192));
        assert_eq!(PackedWaveformVal::from_f32(1.0), PackedWaveformVal(255));
    }

    #[test]
    fn waveform_val_to_from_f32() {
        for val in 0..=u8::MAX {
            let val = PackedWaveformVal(val);
            assert_eq!(val, PackedWaveformVal::from_f32(val.to_f32()));
        }
    }

    #[test]
    fn waveform_val_from_f32_out_of_range() {
        assert_eq!(PackedWaveformVal::from_f32(-0.5), PackedWaveformVal(0));
        assert_eq!(PackedWaveformVal::from_f32(1.5), PackedWaveformVal(255));
        assert_eq!(PackedWaveformVal::from_f32(f32::NAN), PackedWaveformVal(0));
    }

    #[test]
    fn pack_and_unpack_bins() {
        assert_eq!(size_of::<PackedFilteredWaveformBin>(), 8);
        let bin = |peak, energy| WaveformBin { peak, energy };
        let unpacked = FilteredWaveformBin {
            all: bin(1.0, 0.8),
            low: bin(0.7, 0.6),
            mid: bin(0.5, 0.4),
            high: bin(0.3, 0.0),
        };
        let packed = PackedFilteredWaveformBin::from(unpacked);
        assert_eq!(packed.all.peak, PackedWaveformVal(255));
        assert_eq!(packed.high.energy, PackedWaveformVal(0));
        let restored = FilteredWaveformBin::from(packed);
        assert_near_by(restored.low.energy, unpacked.low.energy, 0.005);
        assert_eq!(packed, restored.into());
    }

    #[test]
    fn merge_bins() {
        let merged = FilteredWaveformBin::merge(&[
            scaled_bin(0.4, 0.3),
            scaled_bin(0.8, 0.1),
            scaled_bin(0.2, 0.0),
        ]);
        // sqrt((0.09 + 0.01 + 0.0) / 3)
        let energy = 0.182_574_19;
        assert_bin_near(merged, scaled_bin(0.8, energy));
        assert_eq!(
            FilteredWaveformBin::merge(&[]),
            FilteredWaveformBin::default()
        );
    }

    fn flatness(low: f32, mid: f32, high: f32) -> f32 {
        Bands {
            all: 1.0,
            low,
            mid,
            high,
        }
        .map(|energy| WaveformBin { peak: 0.0, energy })
        .spectral_flatness()
    }

    #[test]
    fn spectral_flatness_of_power() {
        // Independent of the scale, even for tiny values
        for scale in [1.0f32, 1e-3, 1e-30] {
            let scaled = |low, mid, high| flatness(low * scale, mid * scale, high * scale);
            // cbrt(1 * 0.01 * 0.01) / ((1 + 0.01 + 0.01) / 3)
            assert_near_by(scaled(1.0, 0.1, 0.1), 0.136_516, 1e-5);
            assert_near_by(scaled(0.1, 0.1, 1.0), 0.136_516, 1e-5);
            assert_eq!(scaled(1.0, 0.5, 0.0), 0.0);
        }
    }

    #[test]
    fn spectral_flatness_of_invalid_energy() {
        for low in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(flatness(low, 1.0, 1.0), 1.0);
        }
        assert_eq!(flatness(f32::MIN, 1.0, 1.0), 0.0);
    }

    #[test]
    fn spectral_flatness_one() {
        for val in 0..=u8::MAX {
            let val = PackedWaveformVal(val).to_f32();
            let bin = WaveformBin {
                peak: val,
                energy: val,
            };
            let bin = FilteredWaveformBin {
                all: bin,
                low: bin,
                mid: bin,
                high: bin,
            };
            assert_near(bin.spectral_flatness(), 1.0);
        }
    }
}

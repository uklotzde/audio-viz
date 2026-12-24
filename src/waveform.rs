// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

/// 8-bit value for storing waveforms
///
/// Maps the range `0..=1` linearly to `0..=255`. The resolution is too low
/// for quiet signals. Do all calculations with `f32` values instead.
#[derive(Debug, Clone, Copy, Eq, PartialEq, PartialOrd, Ord, Default)]
#[repr(transparent)]
pub struct WaveformVal(pub u8);

impl WaveformVal {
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

    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
}

impl From<WaveformVal> for u8 {
    fn from(value: WaveformVal) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FilteredWaveformVal {
    pub all: f32,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}

impl FilteredWaveformVal {
    /// RGB color with full brightness
    #[must_use]
    pub fn spectral_rgb_color(self) -> (f32, f32, f32) {
        self.spectral_rgb_color_normalized(0.0)
    }

    /// RGB color with brightness limited by [`Self::all`]
    #[must_use]
    pub fn spectral_rgb_color_all(self) -> (f32, f32, f32) {
        self.spectral_rgb_color_normalized(self.all)
    }

    #[must_use]
    fn spectral_rgb_color_normalized(self, max: f32) -> (f32, f32, f32) {
        let Self {
            all: _,
            low,
            mid,
            high,
        } = self;
        // The `max` value is used to control the brightness of the resulting color.
        // Otherwise we would only reach the edges of the RGB space with one component
        // always maxed out.
        let denom = max.max(low).max(mid).max(high);
        if denom == 0.0 {
            return (0.0, 0.0, 0.0);
        }
        let red = low / denom;
        let green = mid / denom;
        let blue = high / denom;
        (red, green, blue)
    }

    /// Squared values of the low, mid, and high band, relative to the strongest band
    ///
    /// Returns `None` for silence.
    #[must_use]
    pub(crate) fn relative_band_powers(self) -> Option<[f32; 3]> {
        let Self {
            all: _,
            low,
            mid,
            high,
        } = self;
        let max = low.max(mid).max(high);
        if max <= 0.0 {
            return None;
        }
        // Scale by the maximum first, because squaring tiny values would underflow.
        Some([low, mid, high].map(|band| (band / max).powi(2)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WaveformBin {
    /// Clamped, absolute peak value in the range `0..=1`
    pub peak: f32,

    /// Clamped and scaled RMS value in the range `0..=1`.
    pub energy: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FilteredWaveformBin {
    pub all: WaveformBin,
    pub low: WaveformBin,
    pub mid: WaveformBin,
    pub high: WaveformBin,
}

impl FilteredWaveformBin {
    /// Peak values
    #[must_use]
    pub const fn peak(&self) -> FilteredWaveformVal {
        let Self {
            all,
            low,
            mid,
            high,
        } = self;
        FilteredWaveformVal {
            all: all.peak,
            low: low.peak,
            mid: mid.peak,
            high: high.peak,
        }
    }

    /// Scaled RMS values
    #[must_use]
    pub const fn energy(&self) -> FilteredWaveformVal {
        let Self {
            all,
            low,
            mid,
            high,
        } = self;
        FilteredWaveformVal {
            all: all.energy,
            low: low.energy,
            mid: mid.energy,
            high: high.energy,
        }
    }

    /// Flatness of the power spectrum in the range `0..=1`
    ///
    /// The ratio of the geometric and the arithmetic mean of the power in each
    /// band, i.e. of the squared energy values.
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
    let (peak, sum) = bins.fold((0.0f32, 0.0), |(peak, sum), bin| {
        let energy = f64::from(bin.energy);
        (peak.max(bin.peak), sum + energy * energy)
    });
    #[expect(clippy::cast_possible_truncation)]
    let energy = (sum / count).sqrt() as f32;
    WaveformBin { peak, energy }
}

/// Compact representation of [`WaveformBin`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PackedWaveformBin {
    pub peak: WaveformVal,
    pub energy: WaveformVal,
}

impl From<WaveformBin> for PackedWaveformBin {
    fn from(from: WaveformBin) -> Self {
        let WaveformBin { peak, energy } = from;
        Self {
            peak: WaveformVal::from_f32(peak),
            energy: WaveformVal::from_f32(energy),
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
/// Only consumes 64 bits. The conversion is lossy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PackedFilteredWaveformBin {
    pub all: PackedWaveformBin,
    pub low: PackedWaveformBin,
    pub mid: PackedWaveformBin,
    pub high: PackedWaveformBin,
}

impl From<FilteredWaveformBin> for PackedFilteredWaveformBin {
    fn from(from: FilteredWaveformBin) -> Self {
        let FilteredWaveformBin {
            all,
            low,
            mid,
            high,
        } = from;
        Self {
            all: all.into(),
            low: low.into(),
            mid: mid.into(),
            high: high.into(),
        }
    }
}

impl From<PackedFilteredWaveformBin> for FilteredWaveformBin {
    fn from(from: PackedFilteredWaveformBin) -> Self {
        let PackedFilteredWaveformBin {
            all,
            low,
            mid,
            high,
        } = from;
        Self {
            all: all.into(),
            low: low.into(),
            mid: mid.into(),
            high: high.into(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{FilteredWaveformBin, PackedFilteredWaveformBin, WaveformBin, WaveformVal};

    /// A bin with different values in each band
    pub(crate) fn scaled_bin(peak: f32, energy: f32) -> FilteredWaveformBin {
        let scaled = |factor| WaveformBin {
            peak: peak * factor,
            energy: energy * factor,
        };
        FilteredWaveformBin {
            all: scaled(1.0),
            low: scaled(0.75),
            mid: scaled(0.5),
            high: scaled(0.25),
        }
    }

    pub(crate) fn assert_near(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-6, "{actual} <> {expected}");
    }

    #[test]
    fn waveform_val_from_f32() {
        assert_eq!(WaveformVal::from_f32(0.0), WaveformVal(0));
        assert_eq!(WaveformVal::from_f32(0.25), WaveformVal(64));
        assert_eq!(WaveformVal::from_f32(0.5), WaveformVal(128));
        assert_eq!(WaveformVal::from_f32(0.75), WaveformVal(192));
        assert_eq!(WaveformVal::from_f32(1.0), WaveformVal(255));
    }

    #[test]
    fn waveform_val_to_from_f32() {
        for val in 0..=u8::MAX {
            let val = WaveformVal(val);
            assert_eq!(val, WaveformVal::from_f32(val.to_f32()));
        }
    }

    #[test]
    fn waveform_val_from_f32_out_of_range() {
        assert_eq!(WaveformVal::from_f32(-0.5), WaveformVal(0));
        assert_eq!(WaveformVal::from_f32(1.5), WaveformVal(255));
        assert_eq!(WaveformVal::from_f32(f32::NAN), WaveformVal(0));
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
        assert_eq!(packed.all.peak, WaveformVal(255));
        assert_eq!(packed.high.energy, WaveformVal(0));
        let restored = FilteredWaveformBin::from(packed);
        assert!((restored.low.energy - unpacked.low.energy).abs() < 0.005);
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
        for (band, factor) in [
            (merged.all, 1.0),
            (merged.low, 0.75),
            (merged.mid, 0.5),
            (merged.high, 0.25),
        ] {
            assert_near(band.peak, factor * 0.8);
            assert_near(band.energy, factor * energy);
        }
        assert_eq!(
            FilteredWaveformBin::merge(&[]),
            FilteredWaveformBin::default()
        );
    }

    #[test]
    fn spectral_flatness_of_power() {
        // Independent of the scale, even for tiny values
        for scale in [1.0, 1e-3, 1e-30] {
            let bin = |energy: f32| WaveformBin {
                peak: 0.0,
                energy: energy * scale,
            };
            let flatness = |low, mid, high| {
                FilteredWaveformBin {
                    all: bin(1.0),
                    low: bin(low),
                    mid: bin(mid),
                    high: bin(high),
                }
                .spectral_flatness()
            };
            // cbrt(1 * 0.01 * 0.01) / ((1 + 0.01 + 0.01) / 3)
            assert!((flatness(1.0, 0.1, 0.1) - 0.136_516).abs() < 1e-5);
            assert!((flatness(0.1, 0.1, 1.0) - 0.136_516).abs() < 1e-5);
            assert_eq!(flatness(1.0, 0.5, 0.0), 0.0);
        }
    }

    #[test]
    fn spectral_flatness_one() {
        for val in 0..=u8::MAX {
            let val = WaveformVal(val).to_f32();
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
            assert!((bin.spectral_flatness() - 1.0).abs() < 1e-6);
        }
    }
}

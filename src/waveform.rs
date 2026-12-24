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
    const MIN_VAL: u8 = u8::MIN;
    const MAX_VAL: u8 = u8::MAX;

    /// Values outside of the range `0..=1` are clamped and NaN becomes 0.
    #[must_use]
    pub fn from_f32(val: f32) -> Self {
        let mapped = (val * (f32::from(Self::MAX_VAL) + 1.0))
            .clamp(f32::from(Self::MIN_VAL), f32::from(Self::MAX_VAL));
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Self(mapped as u8)
    }

    #[must_use]
    pub fn to_f32(self) -> f32 {
        f32::from(self.0) / f32::from(Self::MAX_VAL)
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

    /// <https://en.wikipedia.org/wiki/Spectral_flatness>
    #[must_use]
    pub fn spectral_flatness(&self) -> f32 {
        let FilteredWaveformVal {
            all: _,
            low,
            mid,
            high,
        } = self.energy();
        let arithmetic_mean = (low + mid + high) / 3.0;
        if arithmetic_mean == 0.0 {
            // Perfectly flat spectrum.
            return 1.0;
        }
        debug_assert!(arithmetic_mean > 0.0);
        // The product of tiny values would underflow.
        let geometric_mean = low.cbrt() * mid.cbrt() * high.cbrt();
        debug_assert!(geometric_mean >= 0.0);
        geometric_mean / arithmetic_mean
    }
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
mod tests {
    use super::{FilteredWaveformBin, PackedFilteredWaveformBin, WaveformBin, WaveformVal};

    #[test]
    fn waveform_val_from_f32() {
        assert_eq!(
            WaveformVal::from_f32(0.0),
            WaveformVal(WaveformVal::MIN_VAL)
        );
        assert_eq!(WaveformVal::from_f32(0.25), WaveformVal(64));
        assert_eq!(WaveformVal::from_f32(0.5), WaveformVal(128));
        assert_eq!(WaveformVal::from_f32(0.75), WaveformVal(192));
        assert_eq!(
            WaveformVal::from_f32(1.0),
            WaveformVal(WaveformVal::MAX_VAL)
        );
    }

    #[test]
    fn waveform_val_to_from_f32() {
        for val in WaveformVal::MIN_VAL..=WaveformVal::MAX_VAL {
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
    fn spectral_flatness_one() {
        for val in 0..=u8::MAX {
            let val = f32::from(val) / f32::from(u8::MAX);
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

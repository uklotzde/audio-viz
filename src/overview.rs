// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

//! Post-processing the bins of a whole track.

use super::{FilteredWaveformBin, WaveformBin};

/// Reduce the number of bins
///
/// Merges consecutive bins evenly for obtaining a fixed-width overview.
/// Returns at most `max_bins` bins. All bins are preserved if there are
/// fewer than that.
#[must_use]
pub fn downsample_bins(bins: &[FilteredWaveformBin], max_bins: usize) -> Vec<FilteredWaveformBin> {
    let num_bins = bins.len().min(max_bins);
    if num_bins == 0 {
        return vec![];
    }
    let start_of = |index| start_of_section(bins.len(), num_bins, index);
    (0..num_bins)
        .map(|index| FilteredWaveformBin::merge(&bins[start_of(index)..start_of(index + 1)]))
        .collect()
}

/// Select the loudest bin for each column of the displayed waveform
///
/// Preserves short, loud passages when displaying fewer columns than bins.
/// Bins are repeated when displaying more columns than bins. Always returns
/// `num_columns` bins, which are empty if there are no bins to select from.
#[must_use]
pub fn loudest_bins(bins: &[FilteredWaveformBin], num_columns: usize) -> Vec<FilteredWaveformBin> {
    if bins.is_empty() {
        return vec![Default::default(); num_columns];
    }
    let start_of = |index| start_of_section(bins.len(), num_columns, index);
    (0..num_columns)
        .map(|index| {
            let start = start_of(index);
            let end = start_of(index + 1).max(start + 1);
            bins[start + 1..end]
                .iter()
                .fold(bins[start], |loudest, bin| {
                    if bin.all.energy > loudest.all.energy {
                        *bin
                    } else {
                        loudest
                    }
                })
        })
        .collect()
}

/// Divide `len` items evenly into sections
///
/// Equals `index * len / num_sections`, but doesn't overflow for long tracks
/// on 32-bit platforms.
const fn start_of_section(len: usize, num_sections: usize, index: usize) -> usize {
    index * (len / num_sections) + index * (len % num_sections) / num_sections
}

/// Scale the loudest bin of a track to 1
///
/// Both peak and energy values are scaled independently, each by the maximum
/// of the unfiltered signal ([`FilteredWaveformBin::all`]). The ratios between
/// the frequency bands and thereby the colors are preserved, except for values
/// of a single band that exceed those of the unfiltered signal and are clamped.
///
/// If the number of bins is reduced by [`downsample_bins()`], then normalize the
/// resulting bins and not the original ones. Silence remains unchanged.
pub fn normalize_bins(bins: &mut [FilteredWaveformBin]) {
    let max = bins
        .iter()
        .fold(WaveformBin::default(), |max, bin| WaveformBin {
            peak: max.peak.max(bin.all.peak),
            energy: max.energy.max(bin.all.energy),
        });
    let normalize = |val: &mut f32, max: f32| {
        if max > 0.0 {
            *val = (*val / max).min(1.0);
        }
    };
    for bin in bins {
        let FilteredWaveformBin {
            all,
            low,
            mid,
            high,
        } = bin;
        for WaveformBin { peak, energy } in [all, low, mid, high] {
            normalize(peak, max.peak);
            normalize(energy, max.energy);
        }
    }
}

impl FilteredWaveformBin {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn bin(peak: f32, energy: f32) -> FilteredWaveformBin {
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

    fn assert_near(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-6, "{actual} <> {expected}");
    }

    #[test]
    fn merge_bins() {
        let merged = FilteredWaveformBin::merge(&[bin(0.4, 0.3), bin(0.8, 0.1), bin(0.2, 0.0)]);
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
    fn downsampling_covers_all_bins_evenly() {
        for len in [0, 1, 9, 10, 11, 25, 99, 100, 101] {
            // Each input bin is the loudest one once.
            for loudest in 0..len {
                let mut bins = vec![bin(0.1, 0.1); len];
                bins[loudest].all.peak = 1.0;
                let overview = downsample_bins(&bins, 10);
                assert_eq!(overview.len(), len.min(10));
                let index = overview
                    .iter()
                    .position(|bin| bin.all.peak >= 1.0)
                    .expect("covered");
                assert!(index * len / overview.len() <= loudest);
                assert!(loudest < (index + 1) * len / overview.len());
            }
        }
    }

    #[test]
    fn downsampling_preserves_few_bins() {
        let bins = [bin(0.4, 0.3), bin(0.8, 0.1)];
        let overview = downsample_bins(&bins, 1000);
        assert_eq!(overview.len(), 2);
        assert_near(overview[0].low.energy, bins[0].low.energy);
        assert_eq!(downsample_bins(&bins, 0), []);
    }

    #[test]
    fn loudest_bins_of_columns() {
        let energies = |num_columns| {
            loudest_bins(
                &[0.1, 0.9, 0.3, 0.2].map(|energy| bin(1.0, energy)),
                num_columns,
            )
            .into_iter()
            .map(|bin| bin.all.energy)
            .collect::<Vec<_>>()
        };
        assert_eq!(energies(0), []);
        assert_eq!(energies(1), [0.9]);
        assert_eq!(energies(2), [0.9, 0.3]);
        assert_eq!(energies(3), [0.1, 0.9, 0.3]);
        // More columns than bins
        assert_eq!(energies(8), [0.1, 0.1, 0.9, 0.9, 0.3, 0.3, 0.2, 0.2]);
        assert_eq!(loudest_bins(&[], 3), [FilteredWaveformBin::default(); 3]);
    }

    #[test]
    fn normalizing_scales_the_loudest_bin() {
        let mut bins = [bin(0.004, 0.001), bin(0.002, 0.002), bin(0.0, 0.0)];
        normalize_bins(&mut bins);
        for (actual, expected) in bins
            .iter()
            .zip([bin(1.0, 0.5), bin(0.5, 1.0), bin(0.0, 0.0)])
        {
            assert_near(actual.all.peak, expected.all.peak);
            assert_near(actual.all.energy, expected.all.energy);
            assert_near(actual.low.peak, expected.low.peak);
            assert_near(actual.mid.energy, expected.mid.energy);
            assert_near(actual.high.peak, expected.high.peak);
        }
    }

    #[test]
    fn normalizing_clamps_single_bands() {
        let mut bins = [bin(0.5, 0.5)];
        // Filtering might increase the peak value.
        bins[0].low.peak = 0.6;
        normalize_bins(&mut bins);
        assert_near(bins[0].low.peak, 1.0);
    }

    #[test]
    fn normalizing_preserves_silence() {
        let mut bins = [FilteredWaveformBin::default(); 3];
        normalize_bins(&mut bins);
        assert_eq!(bins, [FilteredWaveformBin::default(); 3]);
        normalize_bins(&mut []);
    }
}

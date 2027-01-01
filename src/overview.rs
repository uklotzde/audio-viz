// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

//! Post-processing the bins of a whole track.

use super::{FilteredWaveformBin, WaveformBin};

/// Reduce the number of bins
///
/// Merges consecutive bins evenly for obtaining a fixed-width overview.
/// Returns at most `max_bins` bins. All bins are preserved if there are
/// fewer than that.
///
/// Negative and non-finite values (NaN or infinite) are treated as silence and
/// replaced with 0.
#[must_use]
pub fn downsample_bins(bins: &[FilteredWaveformBin], max_bins: usize) -> Vec<FilteredWaveformBin> {
    sections(bins, bins.len().min(max_bins))
        .map(FilteredWaveformBin::merge)
        .collect()
}

/// Select the loudest bin for each column of the displayed waveform
///
/// Preserves short, loud passages when displaying fewer columns than bins.
/// Bins are repeated when displaying more columns than bins. Always returns
/// `num_columns` bins, which are empty if there are no bins to select from.
///
/// Negative and non-finite values (NaN or infinite) are treated as silence and
/// replaced with 0.
#[must_use]
pub fn loudest_bins(bins: &[FilteredWaveformBin], num_columns: usize) -> Vec<FilteredWaveformBin> {
    sections(bins, num_columns)
        .map(|section| {
            // The first of multiple, equally loud bins wins. `Iterator::max_by()`
            // would return the last one, which might have a different color.
            section
                .iter()
                .map(|bin| bin.map(WaveformBin::invalid_to_silence))
                .reduce(|loudest, bin| {
                    if bin.all.energy > loudest.all.energy {
                        bin
                    } else {
                        loudest
                    }
                })
                .unwrap_or_default()
        })
        .collect()
}

/// Divide the bins evenly into consecutive sections
///
/// Each section contains at least one bin, i.e. bins are repeated if there are
/// more sections than bins. The sections are only empty if there are no bins.
fn sections(
    bins: &[FilteredWaveformBin],
    num_sections: usize,
) -> impl Iterator<Item = &[FilteredWaveformBin]> {
    (0..num_sections).map(move |index| {
        let start = start_of_section(bins.len(), num_sections, index);
        let end = start_of_section(bins.len(), num_sections, index + 1).max(start + 1);
        bins.get(start..end).unwrap_or_default()
    })
}

/// Calculate `index * len / num_sections`
const fn start_of_section(len: usize, num_sections: usize, index: usize) -> usize {
    // Only the product might exceed the range of `usize`. The quotient doesn't
    // exceed `len`, because `index` doesn't exceed `num_sections`.
    (index as u128 * len as u128 / num_sections as u128) as usize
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
///
/// Negative and non-finite values (NaN or infinite) are treated as silence and
/// replaced with 0.
pub fn normalize_bins(bins: &mut [FilteredWaveformBin]) {
    let mut max = WaveformBin::default();
    for bin in bins.iter_mut() {
        // A single non-finite value would otherwise affect the maximum and
        // thereby all bins.
        *bin = bin.map(WaveformBin::invalid_to_silence);
        max.peak = max.peak.max(bin.all.peak);
        max.energy = max.energy.max(bin.all.energy);
    }
    let normalize = |val: &mut f32, max: f32| {
        if max > 0.0 {
            *val = (*val / max).min(1.0);
        }
    };
    for bin in bins {
        for WaveformBin { peak, energy } in bin.each_mut() {
            normalize(peak, max.peak);
            normalize(energy, max.energy);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::waveform::tests::{assert_bin_near, assert_near, scaled_bin as bin};

    use super::*;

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
    fn sections_of_long_tracks() {
        // The intermediate products exceed 32 bits.
        for (len, num_sections) in [(540_000, 120_000), (54_000, 100_000)] {
            let start_of = |index| start_of_section(len, num_sections, index);
            assert_eq!(start_of(0), 0);
            assert_eq!(start_of(num_sections / 2), len / 2);
            assert_eq!(start_of(num_sections), len);
            assert!((0..=num_sections).map(start_of).is_sorted());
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
            assert_bin_near(*actual, expected);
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

    #[test]
    fn invalid_values_are_silence() {
        let silence = bin(0.0, 0.0);
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.75] {
            let invalid = bin(invalid, invalid);
            let bins = [bin(0.5, 0.5), invalid, bin(0.25, 0.25)];

            let mut normalized = bins;
            normalize_bins(&mut normalized);
            assert_eq!(normalized, [bin(1.0, 1.0), silence, bin(0.5, 0.5)]);
            let mut normalized = [invalid];
            normalize_bins(&mut normalized);
            assert_eq!(normalized, [silence]);

            assert_eq!(loudest_bins(&[invalid, bins[0]], 1), [bins[0]]);
            assert_eq!(loudest_bins(&bins, 3), [bins[0], silence, bins[2]]);

            assert_eq!(downsample_bins(&bins, 3), [bins[0], silence, bins[2]]);
            assert_eq!(
                downsample_bins(&bins, 1),
                downsample_bins(&[bins[0], silence, bins[2]], 1)
            );
        }
    }

    #[test]
    fn invalid_values_do_not_affect_other_bands() {
        for invalid in [f32::NAN, -0.5] {
            let mut bins = [bin(0.5, 0.5)];
            bins[0].low.peak = invalid;
            normalize_bins(&mut bins);
            let mut expected = bin(1.0, 1.0);
            expected.low.peak = 0.0;
            assert_eq!(bins, [expected]);
        }
    }
}

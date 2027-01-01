// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

#![doc = include_str!("../README.md")]

mod bands;
pub use bands::Bands;

mod color;
pub use color::{SpectralColorConfig, SpectralGains, SpectralPalette, blended_spectral_colors};

mod filter;
pub use filter::{
    ThreeBandFilterFreqConfig, WaveformFilter, WaveformFilterConfig, WaveformFilterConfigError,
};

mod overview;
pub use overview::{downsample_bins, loudest_bins, normalize_bins};

mod response;

mod waveform;
pub use waveform::{
    FilteredWaveformBin, FilteredWaveformVal, PackedFilteredWaveformBin, PackedWaveformBin,
    PackedWaveformVal, WaveformBin,
};

mod weighting;
pub use weighting::InputWeighting;

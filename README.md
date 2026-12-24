<!-- SPDX-FileCopyrightText: The audio-viz authors -->
<!-- SPDX-License-Identifier: MPL-2.0 -->

# audio-viz

[![crates.io](https://img.shields.io/crates/v/audio-viz.svg)](https://crates.io/crates/audio-viz)
[![Docs](https://docs.rs/audio-viz/badge.svg)](https://docs.rs/audio-viz)
[![Dependencies](https://deps.rs/repo/github/uklotzde/audio-viz/status.svg)](https://deps.rs/repo/github/uklotzde/audio-viz)
[![Testing](https://github.com/uklotzde/audio-viz/actions/workflows/test.yaml/badge.svg)](https://github.com/uklotzde/audio-viz/actions/workflows/test.yaml)
[![License: MPL 2.0](https://img.shields.io/badge/License-MPL_2.0-blue.svg)](https://opensource.org/licenses/MPL-2.0)

Tooling for colorful audio waveform visualization.

- Analyzes streams of audio samples (mono or multi-channel), divided into windows.
- Optional A-weighting for approximating the perceived loudness. Disabled by default, because it
  nearly erases kicks from the waveform.
- The results of filtered peak and energy values are stored in one _bin_ per window.
- Each _bin_ is sufficient for calculating
  - Peak
  - Energy
  - Spectral flatness
  - Spectral RGB color
- The colors of adjacent _bins_ could be blended smoothly, using a custom palette.
- Gains for each frequency band prevent that the bass dominates the colors, without affecting the
  height of the waveform. They could be customized or calculated from the filter configuration.
- Consecutive _bins_ could be merged for a fixed-width overview of a track.
- The _bins_ of a track could be normalized according to the loudest one.
- Each _bin_ could be packed into only 64 bits for storage. Values that exceed 1 are clamped, i.e.
  normalize loud tracks beforehand.

## Usage

```rust
use audio_viz::{
    SpectralColorConfig, WaveformFilter, WaveformFilterConfig, blended_spectral_colors,
    downsample_bins, normalize_bins,
};

let filter_config = WaveformFilterConfig {
    sample_rate_hz: 48_000.0,
    ..Default::default()
};
let color_config = SpectralColorConfig {
    // The overview below has 100 columns for one second.
    blend_radius: SpectralColorConfig::blend_radius_for(100.0),
    ..SpectralColorConfig::for_filter(&filter_config).expect("valid config")
};
let mut filter = WaveformFilter::new(filter_config).expect("valid config");

// Analyze one second of stereo silence.
let mut bins = vec![];
for frame in std::iter::repeat_n([0.0, 0.0], 48_000) {
    bins.extend(filter.add_frame(&frame));
}
bins.extend(filter.finish());

// Create an overview and calculate the height and color of each column.
let mut overview = downsample_bins(&bins, 100);
normalize_bins(&mut overview);
let energy = overview.iter().map(|bin| bin.energy()).collect::<Vec<_>>();
let colors = blended_spectral_colors(&energy, &color_config);
assert_eq!(100, colors.len());
```

## License

Licensed under the Mozilla Public License 2.0 (MPL-2.0) (see [MPL-2.0.txt](LICENSES/MPL-2.0.txt) or
<https://www.mozilla.org/MPL/2.0/>).

Permissions of this copyleft license are conditioned on making available source code of licensed
files and modifications of those files under the same license (or in certain cases, one of the GNU
licenses). Copyright and license notices must be preserved. Contributors provide an express grant of
patent rights. However, a larger work using the licensed work may be distributed under different
terms and without source code for files added in the larger work.

### Contribution

Any contribution intentionally submitted for inclusion in the work by you shall be licensed under
the Mozilla Public License 2.0 (MPL-2.0).

It is required to add the following header with the corresponding
[SPDX short identifier](https://spdx.dev/ids/) to the top of each file:

```text
// SPDX-License-Identifier: MPL-2.0
```

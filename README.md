<!-- SPDX-FileCopyrightText: The audio-viz authors -->
<!-- SPDX-License-Identifier: MPL-2.0 -->

# audio-viz

[![crates.io](https://img.shields.io/crates/v/audio-viz.svg)](https://crates.io/crates/audio-viz)
[![Docs](https://docs.rs/audio-viz/badge.svg)](https://docs.rs/audio-viz)
[![Dependencies](https://deps.rs/repo/github/uklotzde/audio-viz/status.svg)](https://deps.rs/repo/github/uklotzde/audio-viz)
[![Testing](https://github.com/uklotzde/audio-viz/actions/workflows/test.yaml/badge.svg)](https://github.com/uklotzde/audio-viz/actions/workflows/test.yaml)
[![License: MPL 2.0](https://img.shields.io/badge/License-MPL_2.0-blue.svg)](https://opensource.org/licenses/MPL-2.0)

Tooling for colorful audio waveform visualization.

- Analyzes streams of mono or multi-channel audio samples.
- Provides peak, energy, spectral flatness, and an RGB color for each section of the waveform.
- Blends colors smoothly, with customizable palettes and gains.
- Creates normalized, fixed-width overviews of entire tracks.
- Supports a compact format for storage.

## Usage

```rust
use audio_viz::{
    SpectralColorConfig, WaveformFilter, WaveformFilterConfig, blended_spectral_colors,
    downsample_bins, normalize_bins,
};

let mut filter = WaveformFilter::new(WaveformFilterConfig {
    sample_rate_hz: 48_000.0,
    ..Default::default()
})
.expect("valid config");
let color_config = SpectralColorConfig {
    // The overview below has 100 columns for one second.
    blend_radius: SpectralColorConfig::blend_radius_for(100.0),
    ..SpectralColorConfig::for_filter(&filter)
};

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

### Contribution

Any contribution intentionally submitted for inclusion in the work by you shall be licensed under
the Mozilla Public License 2.0 (MPL-2.0).

It is required to add the following header with the corresponding
[SPDX short identifier](https://spdx.dev/ids/) to the top of each file:

```text
// SPDX-License-Identifier: MPL-2.0
```

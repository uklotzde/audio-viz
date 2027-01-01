<!-- SPDX-FileCopyrightText: The audio-viz authors -->
<!-- SPDX-License-Identifier: MPL-2.0 -->

# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Changes before version 0.12.0 are only documented by the
[commit history](https://github.com/uklotzde/audio-viz/commits/v0.11.0).

## [Unreleased]

## [0.13.0] - 2027-01-01

### Added

- `SpectralColorConfig::DEFAULT_BLEND_SECS`.

### Changed

- **Breaking:** `WaveformFilter::new()` takes the sample rate as a separate argument. It replaces
  `WaveformFilterConfig::sample_rate_hz`, which silently defaulted to 44.1 kHz.
- **Breaking:** The duration `SpectralColorConfig::blend_secs` replaces `blend_radius`. Pass the
  number of values per second to `blended_spectral_colors()` instead.
- **Breaking:** Rename `WaveformVal` to `PackedWaveformVal`.
- `blended_spectral_colors()` accepts any iterator of owned or borrowed values. An empty array
  literal needs a type annotation.
- Increase the minimum supported Rust version to 1.101.

### Removed

- **Breaking:** The `Default` implementation of `WaveformFilter`. Use `WaveformFilter::new()` with
  the actual sample rate.
- **Breaking:** `SpectralColorConfig::blend_radius_for()`. The radius is calculated internally.
- **Breaking:** `WaveformVal::is_zero()` and the conversion from `WaveformVal` into `u8`. Use the
  public field instead.
- **Breaking:** `FilteredWaveformVal::spectral_rgb_color()` and
  `FilteredWaveformVal::spectral_rgb_color_all()`. Use `blended_spectral_colors()` instead, which
  results in different colors.

### Fixed

- `add_frame()` treats channels that are missing in a frame as silence. Their filters were paused,
  which caused a burst when the channel returned and a wrong energy of the last bin.
- `normalize_bins()`, `downsample_bins()`, `loudest_bins()`, and `FilteredWaveformBin::merge()`
  treat non-finite values as silence. A single one of them could corrupt the whole waveform.
- The same functions treat negative values as silence. `downsample_bins()` and
  `FilteredWaveformBin::merge()` turned negative energy values into positive ones, while
  `normalize_bins()` and `loudest_bins()` could return negative values.
- `blended_spectral_colors()` returns black instead of `None` for a mix of black palette colors.
- `blended_spectral_colors()` clamps `white_reduction`, `brightness`, and the palette colors to the
  range `0..=1` and treats NaN as 0. The resulting colors could be out of range or NaN.
- `blended_spectral_colors()` treats negative levels as silence. They corrupted adjacent colors.

## [0.12.0] - 2026-12-27

### Changed

- **Breaking:** `SpectralGains::for_filter()` and `SpectralColorConfig::for_filter()` take a
  `WaveformFilter` instead of a `WaveformFilterConfig` and no longer return a `Result`.
- Improve the accuracy of A-weighting, especially for low sample rates and high frequencies.

### Fixed

- `spectral_flatness()` treats non-finite energy values as silence instead of returning NaN or
  panicking in debug builds.
- `add_frame()` treats an empty frame as silence on all channels instead of only on the first one.

[Unreleased]: https://github.com/uklotzde/audio-viz/compare/v0.13.0...HEAD
[0.13.0]: https://github.com/uklotzde/audio-viz/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/uklotzde/audio-viz/compare/v0.11.0...v0.12.0

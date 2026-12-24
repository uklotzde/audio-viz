// SPDX-FileCopyrightText: The audio-viz authors
// SPDX-License-Identifier: MPL-2.0

/// One value for the unfiltered signal and for each frequency band
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bands<T> {
    /// Unfiltered signal
    pub all: T,
    pub low: T,
    pub mid: T,
    pub high: T,
}

impl<T> Bands<T> {
    /// Convert each value
    #[must_use]
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> Bands<U> {
        let Self {
            all,
            low,
            mid,
            high,
        } = self;
        Bands {
            all: f(all),
            low: f(low),
            mid: f(mid),
            high: f(high),
        }
    }

    /// All values, ordered by declaration
    pub(crate) fn into_array(self) -> [T; 4] {
        let Self {
            all,
            low,
            mid,
            high,
        } = self;
        [all, low, mid, high]
    }

    /// Mutable references to all values, ordered by declaration
    pub(crate) const fn each_mut(&mut self) -> [&mut T; 4] {
        let Self {
            all,
            low,
            mid,
            high,
        } = self;
        [all, low, mid, high]
    }
}

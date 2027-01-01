// Part of the LLVM Project, under the Apache License v2.0 with LLVM Exceptions.
// See https://llvm.org/LICENSE.txt for license information.
// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception

/// llvm/Support/UnicodeCharRanges.h::UnicodeCharSet over closed ranges.
pub(crate) struct UnicodeCharSet<'ranges> {
    ranges: &'ranges [(u32, u32)],
}

impl<'ranges> UnicodeCharSet<'ranges> {
    /// Constructs a set from the generated table. The build-time table reader
    /// enforces UnicodeCharSet::rangesAreValid instead of a debug assertion:
    /// each lower bound is at most its upper bound, and each upper bound is
    /// strictly before the next lower bound.
    pub(crate) const fn from_generated_ranges(ranges: &'ranges [(u32, u32)]) -> Self {
        Self { ranges }
    }

    pub(crate) fn contains(&self, code_point: u32) -> bool {
        // UnicodeCharSet::contains uses binary_search with heterogeneous
        // comparisons: first Range.Upper < C, then C < Range.Lower.
        let candidate = self
            .ranges
            .partition_point(|&(_, upper)| upper < code_point);
        self.ranges
            .get(candidate)
            .is_some_and(|&(lower, _)| code_point >= lower)
    }
}

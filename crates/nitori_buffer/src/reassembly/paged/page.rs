//! One page of a [`PagedReassemblyBuffer`](super::PagedReassemblyBuffer): the
//! bytes of `[k·S, (k+1)·S)` of the offsets, and which of them are written.

use alloc::{boxed::Box, vec};
use core::fmt;

/// The bytes of one aligned page and the record of which of them are
/// written.
///
/// A byte is written once: [`write`](Self::write) copies only into bytes not
/// written yet, so held data is never replaced by later input.
pub(super) struct Page<const S: usize> {
    bytes: Box<[u8]>,
    written: Written,
}

/// Which bytes of a page are written.
///
/// ```text
///            last byte written
///   Partial ───────────────────▶ Full
///      ▲                          │
///      └──────── unwrite_from ────┘
/// ```
enum Written {
    /// Some bytes are not written: bit `i % 64` of word `i / 64` is set when
    /// byte `i` is written; `count` is the number of bits set. Bits past the
    /// page size, in the last word of a page smaller than 64 bytes, stay
    /// clear.
    Partial { bits: Box<[u64]>, count: usize },
    /// Every byte is written; the bitmap is gone.
    Full,
}

impl<const S: usize> Page<S> {
    /// The number of bitmap words of a page.
    const WORDS: usize = S.div_ceil(u64::BITS as usize);

    /// A page of zeroed bytes in which only `[0, written_below)` counts as
    /// written; `written_below` is below `S`.
    pub(super) fn new(written_below: usize) -> Self {
        let mut bits = vec![0u64; Self::WORDS].into_boxed_slice();
        set_range(&mut bits, 0, written_below);
        Self {
            // Zeroed memory: the bytes between written runs are read by no
            // one, but safe Rust needs them initialized.
            bytes: vec![0u8; S].into_boxed_slice(),
            written: Written::Partial {
                bits,
                count: written_below,
            },
        }
    }

    /// Whether every byte of the page is written.
    pub(super) fn is_full(&self) -> bool {
        matches!(self.written, Written::Full)
    }

    /// The page's bytes, written or not.
    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The page's bytes, handed over whole.
    pub(super) fn into_bytes(self) -> Box<[u8]> {
        self.bytes
    }

    /// Copies the bytes of `source`, which go to `[from, from + len)`, into
    /// those of them not written yet, and marks them written. The range lies
    /// within the page.
    pub(super) fn write(&mut self, from: usize, source: &[u8]) {
        let to = from + source.len();
        let Self { bytes, written } = self;
        let Written::Partial { bits, count } = written else {
            return;
        };
        let mut at = from;
        while at < to {
            let start = next_with(bits, at, to, false);
            if start == to {
                break;
            }
            let end = next_with(bits, start, to, true);
            bytes[start..end].copy_from_slice(&source[start - from..end - from]);
            set_range(bits, start, end);
            *count += end - start;
            at = end;
        }
        if *count == S {
            *written = Written::Full;
        }
    }

    /// The first byte at or after `from` that is not written, or `S` if all
    /// from `from` on are.
    pub(super) fn written_until(&self, from: usize) -> usize {
        match &self.written {
            Written::Partial { bits, .. } => next_with(bits, from, S, false),
            Written::Full => S,
        }
    }

    /// Whether any byte at or after `from` is written.
    pub(super) fn any_written_from(&self, from: usize) -> bool {
        match &self.written {
            Written::Partial { bits, .. } => next_with(bits, from, S, true) < S,
            Written::Full => from < S,
        }
    }

    /// The number of written bytes at or after `from`.
    #[cfg(test)]
    pub(super) fn written_len_from(&self, from: usize) -> usize {
        match &self.written {
            Written::Partial { bits, .. } => (from..S)
                .filter(|&at| bits[at / 64] & (1 << (at % 64)) != 0)
                .count(),
            Written::Full => S.saturating_sub(from),
        }
    }

    /// Forgets the bytes at and after `from`, a position within the page:
    /// they count as not written again.
    pub(super) fn unwrite_from(&mut self, from: usize) {
        match &mut self.written {
            Written::Partial { bits, count } => {
                clear_range(bits, from, S);
                *count = bits.iter().map(|word| word.count_ones() as usize).sum();
            }
            Written::Full => {
                let mut bits = vec![0u64; Self::WORDS].into_boxed_slice();
                set_range(&mut bits, 0, from);
                self.written = Written::Partial { bits, count: from };
            }
        }
    }
}

impl<const S: usize> fmt::Debug for Page<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let written = match &self.written {
            Written::Partial { count, .. } => *count,
            Written::Full => S,
        };
        f.debug_struct("Page")
            .field("size", &S)
            .field("written", &written)
            .finish_non_exhaustive()
    }
}

/// The masks that select the bits `[from, to)` of a bitmap, one for each
/// word they touch, with the word's index.
fn word_masks(from: usize, to: usize) -> impl Iterator<Item = (usize, u64)> {
    let first = from / 64;
    // An empty range touches no word.
    let words_end = if from < to { (to - 1) / 64 + 1 } else { first };
    let last = words_end.saturating_sub(1);
    (first..words_end).map(move |word| {
        let low = if word == first { from % 64 } else { 0 };
        let high = if word == last { (to - 1) % 64 + 1 } else { 64 };
        // `high - low` is between 1 and 64.
        let mask = (u64::MAX >> (64 - (high - low))) << low;
        (word, mask)
    })
}

/// Sets the bits `[from, to)`.
fn set_range(bits: &mut [u64], from: usize, to: usize) {
    for (word, mask) in word_masks(from, to) {
        bits[word] |= mask;
    }
}

/// Clears the bits `[from, to)`.
fn clear_range(bits: &mut [u64], from: usize, to: usize) {
    for (word, mask) in word_masks(from, to) {
        bits[word] &= !mask;
    }
}

/// The first bit in `[from, to)` that is set (`set`) or clear (`!set`), or
/// `to` if there is none.
fn next_with(bits: &[u64], from: usize, to: usize, set: bool) -> usize {
    let mut at = from;
    while at < to {
        let index = at / 64;
        let word = if set { bits[index] } else { !bits[index] };
        let word = word & (u64::MAX << (at % 64));
        if word != 0 {
            return (index * 64 + word.trailing_zeros() as usize).min(to);
        }
        at = (index + 1) * 64;
    }
    to
}

#[cfg(test)]
mod tests;

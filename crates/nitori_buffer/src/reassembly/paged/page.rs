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
    /// Some bytes are not written.
    Partial {
        /// The first byte not written, below the page size: every byte
        /// before it is written.
        prefix: usize,
        /// The written bytes after `prefix`; `None` when there are none, as
        /// for data that arrives in order.
        above: Option<Above>,
    },
    /// Every byte is written.
    Full,
}

/// The written bytes of a page past the first one not written.
struct Above {
    /// Bit `i % 64` of word `i / 64` is set when byte `i` is written, for the
    /// bytes after the prefix. The bits before it mean nothing, and those
    /// past the page size, in the last word of a page smaller than 64 bytes,
    /// stay clear.
    bits: Box<[u64]>,
    /// The number of bytes after the prefix that are written, at least one.
    count: usize,
}

impl<const S: usize> Page<S> {
    /// The number of bitmap words of a page.
    const WORDS: usize = S.div_ceil(u64::BITS as usize);

    /// A page of zeroed bytes in which only `[0, written_below)` counts as
    /// written; `written_below` is below `S`.
    pub(super) fn new(written_below: usize) -> Self {
        Self {
            // Zeroed memory: the bytes between written runs are read by no
            // one, but safe Rust needs them initialized.
            bytes: vec![0u8; S].into_boxed_slice(),
            written: Written::Partial {
                prefix: written_below,
                above: None,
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
        let Written::Partial { prefix, above } = written else {
            return;
        };
        let start = from.max(*prefix);
        if start >= to {
            return;
        }
        let source = &source[start - from..];
        match above {
            None if start == *prefix => {
                bytes[start..to].copy_from_slice(source);
                *prefix = to;
            }
            _ => {
                let held = above.get_or_insert_with(|| Above {
                    bits: vec![0u64; Self::WORDS].into_boxed_slice(),
                    count: 0,
                });
                held.write(bytes, start, source);
                if start == *prefix {
                    let end = next_with(&held.bits, start, S, false);
                    held.count -= end - start;
                    *prefix = end;
                    if held.count == 0 {
                        *above = None;
                    }
                }
            }
        }
        if *prefix == S {
            *written = Written::Full;
        }
    }

    /// The first byte at or after `from` that is not written, or `S` if all
    /// from `from` on are.
    pub(super) fn written_until(&self, from: usize) -> usize {
        match &self.written {
            Written::Partial { prefix, .. } if from <= *prefix => *prefix,
            Written::Partial { above: None, .. } => from,
            Written::Partial {
                above: Some(above), ..
            } => next_with(&above.bits, from, S, false),
            Written::Full => S,
        }
    }

    /// Whether any byte at or after `from` is written.
    pub(super) fn any_written_from(&self, from: usize) -> bool {
        match &self.written {
            Written::Partial { prefix, above } => {
                from < *prefix
                    || above
                        .as_ref()
                        .is_some_and(|above| next_with(&above.bits, from, S, true) < S)
            }
            Written::Full => from < S,
        }
    }

    /// The number of written bytes at or after `from`.
    #[cfg(test)]
    pub(super) fn written_len_from(&self, from: usize) -> usize {
        match &self.written {
            Written::Partial { prefix, above } => {
                prefix.saturating_sub(from)
                    + above.as_ref().map_or(0, |above| {
                        (from.max(*prefix)..S)
                            .filter(|&at| above.bits[at / 64] & (1 << (at % 64)) != 0)
                            .count()
                    })
            }
            Written::Full => S.saturating_sub(from),
        }
    }

    /// Forgets the bytes at and after `from`, a position within the page:
    /// they count as not written again.
    pub(super) fn unwrite_from(&mut self, from: usize) {
        match &mut self.written {
            Written::Partial { prefix, above } => {
                if from <= *prefix {
                    *prefix = from;
                    *above = None;
                } else if let Some(held) = above {
                    held.count = word_masks(*prefix, from)
                        .map(|(word, mask)| (held.bits[word] & mask).count_ones() as usize)
                        .sum();
                    if held.count == 0 {
                        *above = None;
                    } else {
                        clear_range(&mut held.bits, from, S);
                    }
                }
            }
            Written::Full => {
                self.written = Written::Partial {
                    prefix: from,
                    above: None,
                };
            }
        }
    }
}

impl Above {
    /// Copies the bytes of `source`, which go to `bytes` from `from` on, into
    /// those of them not written yet, and marks them written.
    fn write(&mut self, bytes: &mut [u8], from: usize, source: &[u8]) {
        let to = from + source.len();
        let mut at = from;
        while at < to {
            let start = next_with(&self.bits, at, to, false);
            if start == to {
                break;
            }
            let end = next_with(&self.bits, start, to, true);
            bytes[start..end].copy_from_slice(&source[start - from..end - from]);
            set_range(&mut self.bits, start, end);
            self.count += end - start;
            at = end;
        }
    }
}

impl<const S: usize> fmt::Debug for Page<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let written = match &self.written {
            Written::Partial { prefix, above } => {
                prefix + above.as_ref().map_or(0, |above| above.count)
            }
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

//! A byte-array model of the paged buffer under generated writes:
//! out-of-order, overlapping and repeated, with different bytes where they
//! overlap, reads bounded by a limit and releases. The generator is a
//! fixed-seed xorshift, so a failure repeats.

use alloc::{vec, vec::Vec};

use bytes::{Buf, BufMut, BytesMut};

use super::{TestOffset, contiguous_end, off, read_end};
use crate::reassembly::ReassemblyBuffer;
use crate::reassembly::paged::PagedReassemblyBuffer;

/// The offsets the model covers, from the start of its range.
const SPAN: usize = 256;
/// Room above the span for data that goes past it.
const ROOM: usize = 192;
const STEPS: usize = 120;

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A number below `bound`, which is above 0.
    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound as u64).unwrap()
    }
}

/// What the buffer should hold: the byte at each offset of the range, from
/// `base`, until it is handed out or released.
struct Model {
    held: Vec<Option<u8>>,
    /// The read position, from `base`.
    read: usize,
}

impl Model {
    fn new() -> Self {
        Self {
            held: vec![None; SPAN + ROOM],
            read: 0,
        }
    }

    /// The bytes held from the read position on that are contiguous and
    /// below `limit`.
    fn run(&self, limit: usize) -> Vec<u8> {
        self.held[self.read..limit.clamp(self.read, self.held.len())]
            .iter()
            .map_while(|byte| *byte)
            .collect()
    }

    fn consume(&mut self, count: usize) {
        self.held[self.read..self.read + count].fill(None);
        self.read += count;
    }

    fn held_len(&self) -> usize {
        self.held.iter().flatten().count()
    }

    /// The pages of `size` bytes from `base`, aligned to `size`, that hold
    /// a held byte.
    fn page_count(&self, base: u64, size: usize) -> usize {
        let lead = usize::try_from(base % size as u64).unwrap();
        let mut pages = Vec::new();
        for (at, byte) in self.held.iter().enumerate() {
            if byte.is_some() {
                pages.push((at + lead) / size);
            }
        }
        pages.dedup();
        pages.len()
    }
}

/// What the run showed: reads that ended at a page end, and reads across
/// one.
#[derive(Default)]
struct Seen {
    whole_pages: usize,
    across_pages: usize,
}

fn run<O: TestOffset, const S: usize>(base: u64, seed: u64, seen: &mut Seen) {
    let mut random = XorShift(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut buffer = if base == 0 {
        PagedReassemblyBuffer::<O, S>::new()
    } else {
        PagedReassemblyBuffer::<O, S>::starting_at(base)
    };
    let mut model = Model::new();
    let at = |relative: usize| off::<O>(base + relative as u64);
    for _ in 0..STEPS {
        match random.below(10) {
            0..=4 => {
                // Half of the writes start near the read position.
                let start = if random.below(2) == 0 {
                    model.read + random.below(40)
                } else {
                    random.below(SPAN)
                };
                let len = random.below(64);
                let salt = random.below(256);
                let payload: Vec<u8> = (0..len)
                    .map(|i| u8::try_from((salt + i * 7) % 256).unwrap())
                    .collect();
                buffer.write(at(start), &payload).unwrap();
                for (i, byte) in payload.iter().enumerate() {
                    let position = start + i;
                    if position >= model.read && model.held[position].is_none() {
                        model.held[position] = Some(*byte);
                    }
                }
            }
            5 | 6 => {
                let limit = random.below(SPAN + 64);
                let expected = model.run(limit);
                let before = model.read;
                match buffer.read_chunk(at(limit)) {
                    Some(chunk) => {
                        assert!(chunk.has_remaining(), "a chunk is never empty");
                        assert!(chunk.len() <= expected.len());
                        assert_eq!(&*chunk, &expected[..chunk.len()]);
                        if (base + before as u64) % S as u64 + chunk.len() as u64 == S as u64 {
                            seen.whole_pages += 1;
                        }
                        model.consume(chunk.len());
                    }
                    None => assert!(expected.is_empty(), "a chunk was available"),
                }
            }
            7 | 8 => {
                let limit = random.below(SPAN + 64);
                let room = random.below(48);
                let expected = model.run(limit);
                let before = base + model.read as u64;
                let mut target = BytesMut::with_capacity(room).limit(room);
                let copied = buffer.read_into(at(limit), &mut target);
                assert_eq!(
                    copied,
                    expected.len().min(room),
                    "reads stop at room, gap or limit"
                );
                assert_eq!(&target.into_inner()[..], &expected[..copied]);
                if copied as u64 > S as u64 - before % S as u64 {
                    seen.across_pages += 1;
                }
                model.consume(copied);
            }
            _ => {
                let end = random.below(SPAN + 64);
                buffer.release_from(at(end));
                let from = end.max(model.read);
                model.held[from..].fill(None);
            }
        }
        assert_eq!(read_end(&buffer), base + model.read as u64);
        assert_eq!(
            contiguous_end(&buffer),
            base + (model.read + model.run(SPAN + ROOM).len()) as u64
        );
        assert_eq!(buffer.held_len(), model.held_len());
        // A page is kept only while it holds bytes to read, or is the page
        // at the read position.
        assert!(buffer.held_page_count() <= model.page_count(base, S) + 1);
    }
    // Whatever was held, filling the rest reads back as the whole range.
    let filler = vec![0xaa; SPAN + ROOM];
    buffer.write(at(0), &filler).unwrap();
    let mut out = Vec::new();
    while let Some(chunk) = buffer.read_chunk(at(SPAN + ROOM)) {
        out.extend_from_slice(&chunk);
    }
    assert_eq!(out.len(), SPAN + ROOM - model.read);
    for (i, byte) in out.iter().enumerate() {
        assert_eq!(*byte, model.held[model.read + i].unwrap_or(0xaa));
    }
    assert_eq!(read_end(&buffer), base + (SPAN + ROOM) as u64);
}

fn follows_the_model<O: TestOffset, const S: usize>(base: u64) {
    // Each run has its own seed. Miri is too slow for more than one, which
    // does not reach every case.
    let runs = if cfg!(miri) { 1 } else { 150 };
    let mut seen = Seen::default();
    for seed in 1..=runs {
        run::<O, S>(base, seed, &mut seen);
    }
    if S <= 64 && !cfg!(miri) {
        assert!(seen.whole_pages > 0, "no page was handed out whole");
        assert!(seen.across_pages > 0, "no read crossed a page");
    }
}

pub(super) fn follows_the_model_from_zero<O: TestOffset, const S: usize>() {
    follows_the_model::<O, S>(0);
}

/// The range ends just below the largest offset, away from a page
/// boundary.
pub(super) fn follows_the_model_near_the_largest_offset<O: TestOffset, const S: usize>() {
    follows_the_model::<O, S>(O::MAX - (SPAN + ROOM) as u64 - 13);
}

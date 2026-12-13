//! Tests for the reclaimable block.

use alloc::{format, string::ToString, vec::Vec};

use bytes::Buf;
use nitori_bytes::AsBuf;

use super::*;

#[test]
fn a_new_block_is_all_zero() {
    let block = ReclaimableBlock::zeroed(1000);
    assert!(block.size() >= 1000);
    assert_eq!(block.len(), block.size());
    assert!(block.iter().all(|&byte| byte == 0));
}

#[test]
fn a_block_whose_parts_are_gone_is_reclaimed_whole_with_its_bytes() {
    let mut block = ReclaimableBlock::zeroed(64);
    let size = block.size();
    block[..3].copy_from_slice(b"abc");
    let part = block.split_to(3).unwrap();
    assert_eq!(&part[..], b"abc");
    assert_eq!(block.len(), size - 3);
    drop(part);

    assert!(block.try_reclaim());
    assert_eq!(block.len(), size);
    // Not zeroed again: the bytes written before are still there.
    assert_eq!(&block[..3], b"abc");
}

#[test]
fn a_block_with_a_part_left_is_not_reclaimed() {
    let mut block = ReclaimableBlock::zeroed(64);
    let kept = block.split_to(10).unwrap();
    let parts: Vec<_> = (0..3).map(|_| block.split_to(5).unwrap()).collect();
    drop(parts);
    assert!(!block.try_reclaim());
    assert_eq!(block.len(), 0);

    // Keeping one non-empty slice still blocks reclamation.
    assert_eq!(kept.len(), 10);
    assert!(!block.try_reclaim());
    drop(kept);
    assert!(block.try_reclaim());
    assert_eq!(block.len(), block.size());
}

#[test]
fn a_block_never_split_is_reclaimed() {
    let mut block = ReclaimableBlock::zeroed(64);
    assert!(block.try_reclaim());
    assert_eq!(block.len(), block.size());
}

#[test]
fn a_block_is_reclaimed_again_and_again() {
    let mut block = ReclaimableBlock::zeroed(256);
    let size = block.size();
    for round in 0..10u8 {
        while block.len() >= 64 {
            block[..64].fill(round);
            let part = block.split_to(64).unwrap();
            assert!(part.iter().all(|&byte| byte == round));
        }
        assert!(block.try_reclaim());
        assert_eq!(block.len(), size);
    }
}

#[test]
fn zeroed_zero_is_empty_and_reclaimable() {
    let mut block = ReclaimableBlock::zeroed(0);
    assert_eq!(block.size(), 0);
    assert!(block.is_empty());
    assert_eq!(block.len(), 0);

    let empty = block.split_to(0).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert_eq!(&empty[..], b"");

    assert!(block.try_reclaim());
    assert_eq!(block.size(), 0);
    assert!(block.is_empty());
    drop(empty);
    assert!(block.try_reclaim());
}

#[test]
fn zero_length_split_does_not_block_reclaim_or_interfere() {
    let mut block = ReclaimableBlock::zeroed(64);
    let size = block.size();
    block[..4].copy_from_slice(b"init");

    let empty = block.split_to(0).unwrap();
    assert!(empty.is_empty());
    assert_eq!(block.len(), size);

    // The empty slice is still held, yet the block can be reclaimed and mutated
    // without affecting the empty slice.
    assert!(block.try_reclaim());
    assert_eq!(block.len(), size);
    assert_eq!(&block[..4], b"init");

    block.fill(0x7F);
    assert!(empty.is_empty());
    assert_eq!(&empty[..], b"");
    assert!(block.iter().all(|&byte| byte == 0x7F));

    drop(empty);
    assert!(block.try_reclaim());
    assert_eq!(block.len(), size);
}

#[test]
fn nonzero_slice_blocks_reclaim_allows_u8_writes_and_persists_after_reclaim() {
    let mut block = ReclaimableBlock::zeroed(64);
    let size = block.size();
    block.fill(0xAA);

    let split_len = size / 2;
    let mut slice = block.split_to(split_len).unwrap();
    assert_eq!(slice.len(), split_len);
    assert!(!slice.is_empty());
    assert_eq!(block.len(), size - split_len);

    // While the slice is alive, reclaiming fails.
    assert!(!block.try_reclaim());
    assert_eq!(block.len(), 0);

    // Mutate through `&mut [u8]` (`DerefMut` and `AsMut<[u8]>`).
    let buf: &mut [u8] = &mut slice;
    for (idx, byte) in buf.iter_mut().enumerate() {
        *byte = (idx as u8).wrapping_add(1);
    }
    if let Some(first) = slice.as_mut().first_mut() {
        *first = 0xFE;
    }

    let expected_head = slice.as_ref().to_vec();
    assert_eq!(slice, *expected_head.as_slice());

    drop(slice);
    assert!(block.try_reclaim());
    assert_eq!(block.len(), size);

    // Verify every initialized byte across the whole reclaimed block.
    assert_eq!(&block[..split_len], expected_head.as_slice());
    assert!(block[split_len..].iter().all(|&byte| byte == 0xAA));
}

#[test]
fn full_block_split_reclaims_full_size_after_drop() {
    let mut block = ReclaimableBlock::zeroed(64);
    let size = block.size();

    let mut whole = block.split_to(size).unwrap();
    assert_eq!(whole.len(), size);
    assert!(block.is_empty());
    assert!(!block.try_reclaim());

    whole.fill(0x3C);
    drop(whole);

    assert!(block.try_reclaim());
    assert_eq!(block.len(), size);
    assert!(block.iter().all(|&byte| byte == 0x3C));
}

#[test]
fn reclaimable_slice_traits_work() {
    let mut block = ReclaimableBlock::zeroed(32);
    block[..3].copy_from_slice(b"abc");
    block[3..6].copy_from_slice(b"abc");
    let a = block.split_to(3).unwrap();
    let b = block.split_to(3).unwrap();
    assert_eq!(a, b);
    assert_eq!(a, b"abc"[..]);
    assert_eq!(a.as_ref(), b"abc");
    assert_eq!(format!("{a:?}"), "ReclaimableSlice { len: 3 }");
}

#[test]
fn a_split_past_the_length_fails_and_leaves_the_block() {
    let mut block = ReclaimableBlock::zeroed(64);
    let size = block.size();
    block[..2].copy_from_slice(b"ab");
    let head = block.split_to(2).unwrap();
    let remaining = block.len();
    assert_eq!(remaining, size - 2);

    let error = block.split_to(remaining + 1).unwrap_err();
    assert_eq!((error.at(), error.length()), (remaining + 1, remaining));
    assert_eq!(
        error.to_string(),
        format!(
            "cannot cut {} bytes off a buffer of {remaining} bytes",
            remaining + 1
        )
    );
    assert_eq!(block.len(), remaining);

    // Nothing was cut, so the one piece out is the only thing in the way.
    assert!(!block.try_reclaim());
    drop(head);
    assert!(block.try_reclaim());
    assert_eq!(block.len(), size);

    // The whole length is not past it.
    assert_eq!(block.split_to(size).unwrap().len(), size);
}

#[test]
fn a_slice_lends_its_initialized_bytes_as_cursors() {
    let mut block = ReclaimableBlock::zeroed(16);
    block[..3].copy_from_slice(b"abc");
    let slice = block.split_to(3).unwrap();
    let mut first = slice.as_buf();
    let second = slice.as_buf();
    assert_eq!(first.remaining(), 3);
    assert_eq!(first.get_u8(), b'a');
    // Advancing one cursor leaves the slice and the other cursor unchanged.
    assert_eq!(second.chunk(), b"abc");
    assert_eq!(first.chunk(), b"bc");
    assert_eq!(slice.as_buf().remaining(), 3);
    assert_eq!(slice.as_buf().as_ptr(), slice.as_ptr());
    assert!(!block.try_reclaim());
    // The last use of the cursors is above, so the slice can be dropped.
    drop(slice);
    assert!(block.try_reclaim());
}

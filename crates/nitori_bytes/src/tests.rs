extern crate alloc;

use alloc::vec::Vec;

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
    let part = block.split_to(3);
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
    let kept = block.split_to(10);
    let parts: Vec<_> = (0..3).map(|_| block.split_to(5)).collect();
    drop(parts);
    assert!(!block.try_reclaim());
    assert_eq!(block.len(), 0);

    // A part frozen into `Bytes` still counts.
    let frozen = kept.freeze();
    assert!(!block.try_reclaim());
    drop(frozen);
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
            let part = block.split_to(64);
            assert!(part.iter().all(|&byte| byte == round));
        }
        assert!(block.try_reclaim());
        assert_eq!(block.len(), size);
    }
}

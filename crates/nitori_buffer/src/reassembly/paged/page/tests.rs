//! Tests for the page.

use alloc::vec::Vec;

use super::{Page, Written, clear_range, next_with, set_range};

#[test]
fn runs_across_words() {
    let mut bits = [0u64; 4];
    set_range(&mut bits, 3, 130);
    assert_eq!(next_with(&bits, 0, 256, true), 3);
    assert_eq!(next_with(&bits, 3, 256, false), 130);
    assert_eq!(next_with(&bits, 64, 100, false), 100);
    clear_range(&mut bits, 64, 128);
    assert_eq!(next_with(&bits, 10, 256, false), 64);
    assert_eq!(next_with(&bits, 64, 256, true), 128);
    assert_eq!(next_with(&bits, 130, 256, true), 256);
    set_range(&mut bits, 0, 256);
    assert_eq!(bits, [u64::MAX; 4]);
    set_range(&mut bits, 5, 5);
    clear_range(&mut bits, 5, 5);
    assert_eq!(bits, [u64::MAX; 4]);
}

#[test]
fn small_page_fills_without_the_unused_bits() {
    let mut page = Page::<8>::new(2);
    page.write(4, &[4, 5, 6, 7]);
    assert!(!page.is_full());
    assert_eq!(page.written_until(0), 2);
    assert_eq!(page.written_until(4), 8);
    page.write(1, &[9, 9, 9]);
    assert!(page.is_full());
    // Byte 1 was already written: the later input does not replace it.
    assert_eq!(page.bytes(0, 8), &[0, 0, 9, 9, 4, 5, 6, 7]);
    page.unwrite_from(6);
    assert!(!page.is_full());
    assert_eq!(page.written_until(0), 6);
    assert!(!page.any_written_from(6));
    assert!(page.any_written_from(5));
}

/// The number of bytes the page's bitmap counts, or `None` without a bitmap.
fn above_count<const S: usize>(page: &Page<S>) -> Option<usize> {
    match &page.written {
        Written::Partial { above, .. } => above.as_ref().map(|above| above.count),
        Written::Full => None,
    }
}

#[test]
fn only_a_gap_needs_a_bitmap() {
    let mut page = Page::<256>::new(0);
    page.write(0, &[1; 100]);
    page.write(60, &[2; 60]);
    assert_eq!(above_count(&page), None);
    assert_eq!(page.written_until(0), 120);
    assert_eq!(page.written_until(125), 125);
    page.write(130, &[3; 10]);
    page.write(150, &[4; 10]);
    assert_eq!(above_count(&page), Some(20));
    assert_eq!(page.written_until(0), 120);
    assert_eq!(page.written_until(125), 125);
    assert_eq!(page.written_until(130), 140);
    page.write(110, &[5; 25]);
    assert_eq!(above_count(&page), Some(10));
    assert_eq!(page.written_until(0), 140);
    page.write(140, &[6; 10]);
    assert_eq!(above_count(&page), None);
    assert_eq!(page.written_until(0), 160);
    let expected: Vec<u8> = [(1, 100), (2, 20), (5, 10), (3, 10), (6, 10), (4, 10)]
        .into_iter()
        .flat_map(|(byte, len)| core::iter::repeat_n(byte, len))
        .collect();
    assert_eq!(page.bytes(0, 160), expected);
}

#[test]
fn unwriting_keeps_what_lies_before() {
    let gapped = || {
        let mut page = Page::<256>::new(10);
        page.write(20, &[1; 10]);
        page.write(40, &[2; 10]);
        page
    };
    let mut page = gapped();
    page.unwrite_from(25);
    assert_eq!(above_count(&page), Some(5));
    assert_eq!(page.written_until(20), 25);
    assert!(!page.any_written_from(25));
    page.write(10, &[3; 10]);
    assert_eq!(above_count(&page), None);
    assert_eq!(page.written_until(0), 25);

    let mut page = gapped();
    page.unwrite_from(15);
    assert_eq!(above_count(&page), None);
    assert_eq!(page.written_until(0), 10);

    // The bits of a gap that was filled are no longer counted.
    let mut page = Page::<256>::new(0);
    page.write(20, &[1; 10]);
    page.write(5, &[2; 5]);
    page.write(0, &[3; 5]);
    assert_eq!(above_count(&page), Some(10));
    page.unwrite_from(15);
    assert_eq!(above_count(&page), None);
    assert_eq!(page.written_until(0), 10);

    let mut page = gapped();
    page.unwrite_from(5);
    assert_eq!(page.written_until(0), 5);
    page.write(5, &[4; 251]);
    assert!(page.is_full());
    assert_eq!(page.bytes(20, 21)[0], 4);
}

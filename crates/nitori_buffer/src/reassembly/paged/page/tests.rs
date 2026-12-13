//! Tests for the page.

use super::{Page, clear_range, next_with, set_range};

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
    assert_eq!(page.bytes(), &[0, 0, 9, 9, 4, 5, 6, 7]);
    page.unwrite_from(6);
    assert!(!page.is_full());
    assert_eq!(page.written_until(0), 6);
    assert!(!page.any_written_from(6));
    assert!(page.any_written_from(5));
}

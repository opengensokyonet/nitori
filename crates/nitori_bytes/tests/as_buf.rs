use bytes::{Buf, Bytes, BytesMut};
use nitori_bytes::{AsBuf, BytesCursor, ReclaimableBlock};

fn check_cursors<T: AsBuf + ?Sized>(data: &T, expected: &[u8]) {
    let mut first = data.as_buf();
    let mut second = data.as_buf();
    assert_eq!(first.remaining(), expected.len());
    for byte in expected {
        assert_eq!(first.get_u8(), *byte);
    }
    assert!(!first.has_remaining());
    assert_eq!(second.remaining(), expected.len());
    assert_eq!(second.copy_to_bytes(expected.len()).as_ref(), expected);
    assert_eq!(data.as_buf().remaining(), expected.len());
}

#[test]
fn contiguous_sources_borrow_their_bytes() {
    let array = *b"abc";
    let slice = array.as_slice();
    let owned = vec![b'a', b'b', b'c'];
    let shared = Bytes::from_static(b"abc");
    let writable = BytesMut::from(slice);
    for (view, source) in [
        (array.as_buf(), slice),
        (slice.as_buf(), slice),
        (owned.as_buf(), owned.as_slice()),
        (shared.as_buf().into(), &shared[..]),
        (writable.as_buf(), &writable[..]),
    ] {
        assert_eq!(view, b"abc");
        assert_eq!(view.as_ptr(), source.as_ptr());
    }
    check_cursors(slice, slice);
    check_cursors(&slice, slice);
    let mut bytes = *b"abc";
    check_cursors(&bytes.as_mut_slice(), slice);
    check_cursors(&[], b"");
}

#[test]
fn an_advanced_chain_starts_at_the_remaining_bytes() {
    let mut data = Bytes::from_static(b"abc").chain(&b"def"[..]);
    data.advance(1);
    check_cursors(&data, b"bcdef");
    let mut cursor = data.as_buf();
    assert_eq!(cursor.chunk().as_ptr(), data.first_ref().as_ptr());
    cursor.advance(2);
    assert_eq!(cursor.chunk().as_ptr(), data.last_ref().as_ptr());
    assert_eq!(data.chunk(), b"bc");
    data.advance(2);
    check_cursors(&data, b"def");
    data.advance(3);
    check_cursors(&data, b"");
}

#[test]
fn nested_chains_allow_empty_segments() {
    let empty = &b""[..];
    let data = empty
        .chain(&b"ab"[..])
        .chain(empty.chain(&b"cd"[..]))
        .chain(empty);
    check_cursors(&data, b"abcd");
    check_cursors(&empty.chain(empty), b"");
}

#[test]
fn a_reclaimable_slice_lends_its_initialized_bytes() {
    let mut block = ReclaimableBlock::zeroed(16);
    block[..3].copy_from_slice(b"abc");
    let slice = block.split_to(3);
    check_cursors(&slice, b"abc");
    assert_eq!(slice.as_buf().as_ptr(), slice.as_ptr());
    assert!(!block.try_reclaim());
    drop(slice);
    assert!(block.try_reclaim());
}

#[test]
fn bytes_cursor_shares_each_range_and_borrows_the_remainder() {
    let mut source = Bytes::from(b"_abcdef!".to_vec()).slice(..7);
    source.advance(1);
    let mut cursor: BytesCursor<'_> = source.as_buf();
    assert!(cursor.copy_to_bytes(0).is_empty());
    cursor.advance(1);
    let part = (&mut cursor).take(2).copy_to_bytes(2);
    assert!(core::ptr::eq(&part[..], &source[1..3]));
    let rest: &[u8] = cursor.into();
    assert!(core::ptr::eq(rest, &source[3..]));
    assert_eq!(cursor.copy_to_bytes(3).as_ref(), b"def");
    assert!(cursor.chunk().is_empty());
    assert!(cursor.copy_to_bytes(0).is_empty());
    assert_eq!(source.as_buf().chunk(), b"abcdef");
    drop(source);
    assert_eq!(part.as_ref(), b"bc");
}

#[test]
fn references_forward_the_bytes_cursor() {
    fn check<'a, T: AsBuf<Buf<'a> = BytesCursor<'a>>>(source: &'a T) -> Bytes {
        source.as_buf().copy_to_bytes(2)
    }

    let mut data = Bytes::from(b"abc".to_vec());
    let prefix = check(&&data);
    assert!(core::ptr::eq(&prefix[..], &data[..2]));
    let prefix = check(&&mut data);
    assert!(core::ptr::eq(&prefix[..], &data[..2]));
    assert_eq!(data.len(), 3);
}

#[test]
fn chained_bytes_share_single_segment_ranges_and_copy_across_the_boundary() {
    let mut source = Bytes::from(b"_abc".to_vec()).chain(Bytes::from(b"def".to_vec()));
    source.advance(1);
    let mut cursor = source.as_buf();
    let first = cursor.copy_to_bytes(2);
    assert!(core::ptr::eq(&first[..], &source.first_ref()[..2]));
    let middle = cursor.copy_to_bytes(2);
    assert_eq!(middle.as_ref(), b"cd");
    assert_ne!(middle.as_ptr(), source.first_ref()[2..].as_ptr());
    let last = cursor.copy_to_bytes(2);
    assert!(core::ptr::eq(&last[..], &source.last_ref()[1..]));
    assert!(!cursor.has_remaining());
    assert_eq!(source.remaining(), 6);
}

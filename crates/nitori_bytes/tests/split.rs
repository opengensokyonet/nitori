//! Integration tests for `nitori_bytes` (split).

use bytes::{Buf, Bytes, BytesMut};
use core::cell::Cell;
use nitori_bytes::{SplitTo, SplitToError, read_array};

#[test]
fn read_array_handles_changing_chunk_boundaries() {
    struct Alternating<'a> {
        rest: &'a [u8],
        calls: Cell<usize>,
    }

    impl Buf for Alternating<'_> {
        fn remaining(&self) -> usize {
            self.rest.len()
        }

        fn chunk(&self) -> &[u8] {
            let call = self.calls.get();
            self.calls.set(call + 1);
            let width = if call.is_multiple_of(2) { 3 } else { 1 };
            &self.rest[..width.min(self.remaining())]
        }

        fn advance(&mut self, count: usize) {
            self.rest.advance(count);
        }
    }

    let mut input = Alternating {
        rest: b"abcdef!",
        calls: Cell::new(0),
    };
    assert_eq!(read_array::<6>(&mut input).unwrap(), *b"abcdef");
    assert_eq!(input.calls.get(), 3);
    assert_eq!(input.rest, b"!");
}

#[test]
fn short_reads_preserve_the_cursor_and_report_both_lengths() {
    fn assert_value_error<T: Copy + Eq>() {}
    assert_value_error::<SplitToError>();

    let mut input = b"a".as_slice().chain(b"b".as_slice());
    let error = read_array::<3>(&mut input).unwrap_err();
    assert_eq!((error.at(), error.length()), (3, 2));
    assert_eq!(read_array::<0>(&mut input), Ok([]));
    assert_eq!(read_array(&mut input), Ok(*b"ab"));
    assert!(!input.has_remaining());
    assert_eq!(read_array::<0>(&mut input), Ok([]));
    let empty = read_array::<1>(&mut input).unwrap_err();
    assert_eq!((empty.at(), empty.length()), (1, 0));
}

fn pieces<P: SplitTo + AsRef<[u8]>>(mut buffer: P, lengths: &[usize]) -> (Vec<Vec<u8>>, Vec<u8>) {
    let mut out = Vec::new();
    for &length in lengths {
        out.push(buffer.split_to(length).unwrap().as_ref().to_vec());
    }
    (out, buffer.as_ref().to_vec())
}

#[test]
fn slice_pieces_are_consecutive_and_borrowed() {
    let data = b"abcdefgh";
    let (out, rest) = pieces(data.as_slice(), &[2, 0, 3]);
    assert_eq!(out, [b"ab".to_vec(), Vec::new(), b"cde".to_vec()]);
    assert_eq!(rest, b"fgh");

    let mut cursor = data.as_slice();
    let head = cursor.split_to(4).unwrap();
    assert_eq!(head.as_ptr(), data.as_ptr());
    assert_eq!(cursor.as_ptr(), data[4..].as_ptr());
}

#[test]
fn bytes_mut_pieces_share_the_allocation_and_write_independently() {
    let mut buffer = BytesMut::from(&b"abcdefgh"[..]);
    let start = buffer.as_ptr();
    let mut head = SplitTo::split_to(&mut buffer, 3).unwrap();
    assert_eq!(head.as_ptr(), start);
    assert_eq!(buffer.as_ptr(), start.wrapping_add(3));
    head[0] = b'X';
    buffer[0] = b'Y';
    assert_eq!(&head[..], b"Xbc");
    assert_eq!(&buffer[..], b"Yefgh");
}

#[test]
fn splitting_everything_leaves_an_empty_rest() {
    let (out, rest) = pieces(BytesMut::from(&b"abc"[..]), &[3]);
    assert_eq!(out, [b"abc".to_vec()]);
    assert!(rest.is_empty());
    let (out, rest) = pieces(b"abc".as_slice(), &[3]);
    assert_eq!(out, [b"abc".to_vec()]);
    assert!(rest.is_empty());
}

#[test]
fn bytes_pieces_share_the_allocation() {
    let mut buffer = Bytes::from_static(b"abcdefgh");
    let start = buffer.as_ptr();
    let head = SplitTo::split_to(&mut buffer, 3).unwrap();
    assert_eq!(head.as_ptr(), start);
    assert_eq!(buffer.as_ptr(), start.wrapping_add(3));
    assert_eq!(&head[..], b"abc");
    assert_eq!(&buffer[..], b"defgh");

    let (out, rest) = pieces(Bytes::from_static(b"abcdefgh"), &[2, 0, 3]);
    assert_eq!(out, [b"ab".to_vec(), Vec::new(), b"cde".to_vec()]);
    assert_eq!(rest, b"fgh");
}

#[test]
fn slice_split_beyond_the_length_fails_and_keeps_the_buffer() {
    let mut buffer = b"ab".as_slice();
    let error = buffer.split_to(3).unwrap_err();
    assert_eq!((error.at(), error.length()), (3, 2));
    assert_eq!(buffer, b"ab");
    assert_eq!(buffer.split_to(2).unwrap(), b"ab");
}

#[test]
fn bytes_mut_split_beyond_the_length_fails_and_keeps_the_buffer() {
    let mut buffer = BytesMut::from(&b"ab"[..]);
    let error = SplitTo::split_to(&mut buffer, 3).unwrap_err();
    assert_eq!((error.at(), error.length()), (3, 2));
    assert_eq!(&buffer[..], b"ab");
}

#[test]
fn bytes_split_beyond_the_length_fails_and_keeps_the_buffer() {
    let mut buffer = Bytes::from_static(b"ab");
    let error = SplitTo::split_to(&mut buffer, 3).unwrap_err();
    assert_eq!((error.at(), error.length()), (3, 2));
    assert_eq!(
        error.to_string(),
        "cannot cut 3 bytes off a buffer of 2 bytes"
    );
    assert_eq!(&buffer[..], b"ab");
}

#[test]
fn the_check_fails_only_past_the_length() {
    assert!(SplitToError::check(0, 0).is_ok());
    assert!(SplitToError::check(2, 2).is_ok());
    let error = SplitToError::check(3, 2).unwrap_err();
    assert_eq!((error.at(), error.length()), (3, 2));
}

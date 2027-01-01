//! Integration tests for `nitori_bytes` (join).

use bytes::Bytes;
use nitori_bytes::Join;

fn join_owned<T>(first: T, others: impl IntoIterator<Item = T>) -> T
where
    T: for<'sep> Join<'sep>,
{
    let separator = [0xff, 0];
    first.join(&separator, others)
}

#[test]
fn owned_results_outlive_the_separator_and_keep_empty_parts() {
    let parts: [&[u8]; 3] = [b"a", b"", b""];
    let expected = b"\xff\0a\xff\0\xff\0";
    let bytes = join_owned(Bytes::new(), parts.iter().copied().map(Bytes::from_static));
    let vec = join_owned(Vec::new(), parts.iter().map(|part| part.to_vec()));
    assert_eq!(bytes.as_ref(), expected);
    assert_eq!(vec, expected);
}

#[test]
fn bytes_join_only_the_visible_ranges() {
    let data = Bytes::from_static(b"-one-two-");
    let first = data.slice(1..4);
    let second = data.slice(5..8);
    let single = first.clone().join(b"!", []);
    assert_eq!(single.as_ptr(), first.as_ptr());
    assert_eq!(single.as_ref(), b"one");
    let separated = first.clone().join(b"::", [second.clone()]);
    assert_eq!(separated.as_ref(), b"one::two");
    assert_eq!(first.join(b"", [second]).as_ref(), b"onetwo");
}

#[test]
fn vec_keeps_its_allocation_when_there_is_room() {
    let mut first = Vec::with_capacity(16);
    first.extend_from_slice(b"a");
    let start = first.as_ptr();
    let joined = first.join(b"::", [b"b".to_vec(), b"c".to_vec()]);
    assert_eq!(joined, b"a::b::c");
    assert_eq!(joined.as_ptr(), start);
}

struct Segments<'a>(Vec<&'a [u8]>);

impl<'a, 'sep: 'a> Join<'sep> for Segments<'a> {
    fn join(mut self, separator: &'sep [u8], others: impl IntoIterator<Item = Self>) -> Self {
        for other in others {
            self.0.push(separator);
            self.0.extend(other.0);
        }
        self
    }
}

#[test]
fn segments_can_borrow_a_local_separator() {
    let separator = *b"|";
    let first = Segments(vec![b"a", b"b"]);
    let joined = first.join(&separator, [Segments(vec![b"c"])]);
    assert_eq!(joined.0.concat(), b"ab|c");
    assert!(core::ptr::eq(joined.0[2], separator.as_slice()));
}

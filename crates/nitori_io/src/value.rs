//! A value with the metadata it was received with or the options it is
//! written or sent with.
use crate::KnownLen;

/// A value with the attributes of its bytes, or an item with its own.
///
/// Read, as [`read_array`](crate::calls::read_array),
/// [`read_le`](crate::calls::read_le) and [`read_be`](crate::calls::read_be)
/// return it, `metadata` is the combined [`Metadata`](crate::Read::Metadata)
/// of the bytes the value was decoded from. Written, `metadata` is the write
/// options of the value's bytes, the `O` of [`Write<O>`](crate::Write).
///
/// Received by [`ReceiveItem`](crate::ReceiveItem), `value` is one item and
/// `metadata` its [`Metadata`](crate::ReceiveItem::Metadata). Offered to
/// [`SendItem<Item, O>`](crate::SendItem), `metadata` is a borrow of the
/// item's options, `&O`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Value<V, M> {
    /// The value.
    pub value: V,
    /// The metadata of its bytes when read, or their write options when
    /// written; for an item, its metadata when received, or a borrow of its
    /// options when sent.
    pub metadata: M,
}

/// The value's encoded length, known at once when the value knows it.
impl<V: KnownLen, M> KnownLen for Value<V, M> {
    type Length = V::Length;
    fn known_len(&self) -> V::Length {
        self.value.known_len()
    }
}

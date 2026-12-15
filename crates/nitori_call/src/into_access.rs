use crate::{DirectAccess, ReceiverAccess};

/// A value that can be consumed to obtain an access.
///
/// An existing [`ReceiverAccess`] passes through unchanged. Byte slices,
/// byte arrays, and byte vectors become a [`DirectAccess`], as do `Bytes`
/// and `BytesMut` with the `bytes` feature and an unpinned `Cursor` with
/// the `std` feature. A receiver can thus be passed by value to an entry
/// that needs an access while keeping its receiver operations unambiguous.
///
/// ```
/// use nitori_call::{DirectAccess, IntoReceiverAccess};
///
/// let access = (*b"abc").into_receiver_access();
/// let same: DirectAccess<[u8; 3]> = access.into_receiver_access();
/// assert_eq!(same.into_inner(), *b"abc");
/// ```
pub trait IntoReceiverAccess {
    /// The access used by the operation.
    type Access: ReceiverAccess;
    /// Turn this input into its access.
    fn into_receiver_access(self) -> Self::Access;
}

impl<A: ReceiverAccess> IntoReceiverAccess for A {
    type Access = A;
    fn into_receiver_access(self) -> A {
        self
    }
}

macro_rules! direct {
    ([$($g:tt)*] $ty:ty) => {
        impl<$($g)*> IntoReceiverAccess for $ty {
            type Access = DirectAccess<Self>;
            fn into_receiver_access(self) -> Self::Access {
                DirectAccess(self)
            }
        }
    };
}

direct!([] & [u8]);
direct!([] &mut [u8]);
direct!([const N: usize] [u8; N]);
direct!([] alloc::vec::Vec<u8>);
#[cfg(feature = "bytes")]
direct!([] bytes::Bytes);
#[cfg(feature = "bytes")]
direct!([] bytes::BytesMut);
#[cfg(feature = "std")]
direct!([T: Unpin] std::io::Cursor<T>);

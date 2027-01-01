#![no_std]
#![feature(impl_trait_in_assoc_type, yield_expr)]
#![doc = include_str!("../README.md")]
#![warn(
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core
)]

extern crate alloc;
#[cfg(any(feature = "std", test))]
extern crate std;

use bytes::{Buf, BufMut};
use core::{
    num::NonZeroUsize,
    pin::Pin,
    task::{Context, Poll},
};

pub mod adapters;

#[doc(hidden)]
pub mod __private {
    //! What the exported macros name.
    pub use bytes;
    pub mod declared {
        //! What `declare_capabilities!` checks: a family declares how it
        //! offers each capability of this crate.
        macro_rules! capabilities {
            ($($cap:ident),+) => {
                $(
                    #[doc = concat!("Stands for [`", stringify!($cap), "`](crate::", stringify!($cap), ").")]
                    pub enum $cap {}
                )+
                /// The family declared how it offers the capability `C`.
                #[diagnostic::on_unimplemented(
                    message = "`{Self}` does not declare how it offers the capability `{C}`",
                    label = "missing from `declare_capabilities!`",
                    note = "declare every capability of `nitori_io` in `declare_capabilities!`: `pass`, `with(helper)`, `own` or `none`"
                )]
                pub trait Declared<C> {}
                /// Compiles when `T` declared every capability.
                pub fn all_declared<T: ?Sized $(+ Declared<$cap>)+>() {}
            };
        }
        // Every capability of this crate. A new one goes here, and gets a
        // rule in `declare_capabilities!` if it takes parameters.
        capabilities!(
            Read,
            ReadChunk,
            Skip,
            AtEnd,
            ExactLen,
            Write,
            WriteLent,
            Flush,
            ReceiveItem,
            SendItem
        );
    }
}
#[cfg(feature = "std")]
pub mod bridge;
mod impls;
mod length;
pub use length::{ByteLength, Infinite, KnownLen, Min};

pub mod calls;
pub mod error;
pub mod helpers;
pub mod prelude;

/// Tell whether this source layer has reached normal EOF at its cursor.
///
/// The query takes no bytes. It can answer once the next byte is available
/// or the source has ended. An answer of `true` means a read into a nonempty
/// buffer at this cursor would report normal EOF. An answer of `false`
/// means a byte is available. A source can answer even while its exact
/// remaining length is unknown, such as a QUIC stream before the peer sends FIN.
#[nitori_call::capability(sync)]
pub trait AtEnd: nitori_call::ReceiverFamily {
    /// Why the source cannot tell what is left of it. A source that always
    /// knows uses `!`.
    type RemainderError;
    /// Wait until the next byte is available or the source has reached EOF.
    /// Register the waker before returning `Pending`.
    fn poll_at_end<'visit>(
        source: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<bool, Self::RemainderError>>
    where
        Self: 'visit;
}

/// Report the exact remaining byte count of this source layer at its cursor.
///
/// A query consumes nothing. It is `Pending` while the length is not known
/// yet but will be, such as a received stream's final size before the peer
/// sends it, and an error when it cannot be known, such as after the stream
/// is reset. A successful read subtracts the number of bytes consumed from a
/// finite count. A known infinite source can report [`Infinite`]. A source
/// whose end cannot be predicted need not implement this capability.
///
/// The count describes reading to normal EOF without an independent change
/// such as seeking or appending data. A subsequent IO failure is still
/// possible. This capability extends [`AtEnd`] and shares its error type.
/// Length queries do not require [`Read`] or [`ReadChunk`].
#[nitori_call::capability(sync)]
pub trait ExactLen: AtEnd {
    /// This source's representation of its exact remaining byte length.
    type Length;
    /// Return the byte length from the current cursor to normal EOF.
    /// Register the waker before returning `Pending`.
    fn poll_remaining_len<'visit>(
        source: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Self::Length, <Self as AtEnd>::RemainderError>>
    where
        Self: 'visit;
}

/// Fill a caller-selected buffer, advancing it by the segment's byte count.
///
/// `Some` reports one segment: the bytes this poll put into the destination
/// and their [`Metadata`](Read::Metadata). A segment has a single metadata
/// value, so a fill stops where the attributes of the source's bytes change,
/// even if that leaves the destination short. On a nonempty destination,
/// `None` means EOF. On an empty destination it means no progress and says
/// nothing about EOF. Empty requests still reach the host, which can report
/// its terminal error first. `Pending` and `Err` must not consume source
/// bytes or advance the destination. Report a completed prefix before a
/// subsequent error. Register the waker before returning `Pending`; retain
/// no pointer into this temporary borrow.
#[nitori_call::capability(sync)]
pub trait Read: nitori_call::ReceiverFamily {
    /// Failure reported by the source.
    type Error;
    /// The attributes shared by the bytes of one segment, such as whether
    /// they arrived in 0-RTT; `()` for a source whose bytes have none. An
    /// adapter that forwards a source names the source's metadata.
    type Metadata;
    /// Try to append one segment to the destination.
    fn poll_read<'visit, Output: BufMut + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
        destination: &mut Output,
    ) -> Poll<ReadResult<Self>>
    where
        Self: 'visit;
}

/// Transfer an owned buffer from the same stream as [`Read`].
///
/// `Some` contains a chunk of between one and `maximum` bytes with the
/// [`Metadata`](Read::Metadata) of all of them: a chunk ends where the
/// attributes of the source's bytes change. `None` means EOF. A chunk need
/// not be contiguous or zero-copy and does not borrow this poll's host
/// access. `Pending` and `Err` consume nothing. There are no recursive
/// defaults: use an explicit conversion helper when one path is not native.
#[nitori_call::capability(sync)]
pub trait ReadChunk: Read {
    /// An owned buffer returned by the source.
    type Chunk: Buf;
    /// Try to take one chunk of at most `maximum` bytes.
    fn poll_read_chunk<'visit>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
        maximum: NonZeroUsize,
    ) -> Poll<ChunkResult<Self>>
    where
        Self: 'visit;
}

/// Advance past bytes of the same stream as [`Read`] without delivering them.
///
/// Each poll skips at most `maximum` bytes. Both the maximum and the
/// skipped count are `usize`. Use [`calls::skip_exact`] for a wider length
/// or [`calls::skip_to_end`] to skip until EOF. `Some(n)` reports the bytes
/// this poll skipped. `None` means EOF. As with [`Read`], the reported count
/// is exactly what the poll consumed, and `Pending` and `Err` consume
/// nothing, so a count kept above this source (a budget, a payload's
/// remainder) stays in step with it across cancellation. Register the waker
/// before returning `Pending`.
///
/// A zero maximum is an empty request, like an empty read buffer: `Some(0)`
/// means no progress and says nothing about EOF, and `Some(0)` is reported
/// for no other maximum. The request still reaches the host, which can report
/// its terminal error or EOF first. `None` always means EOF.
///
/// A source implements this when it can skip natively, without copying, such
/// as a memory buffer advancing its cursor. There is no blanket
/// implementation for readers. [`adapters::ReadSkip`] and
/// [`adapters::ReadChunkSkip`] add this capability to readers.
#[nitori_call::capability(sync)]
pub trait Skip: Read {
    /// Skip up to `maximum` bytes, registering the waker before returning `Pending`.
    fn poll_skip<'visit>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
        maximum: usize,
    ) -> Poll<Result<Option<usize>, <Self as Read>::Error>>
    where
        Self: 'visit;
}

/// Accept a prefix of a caller-selected buffer and advance its cursor,
/// writing it with the options `O`.
///
/// `options` says how the caller wants this segment's bytes written, such
/// as the priority of a send or the path it takes; `()` for a sink that takes
/// none. A sink can implement this capability for several options types,
/// each with its own [`Error`](Write::Error) and [`Report`](Write::Report),
/// for example `Write<()>` beside `Write<O>` when `O` has a default. An
/// adapter that forwards a sink forwards each of its options types.
///
/// `Some` reports one segment: the accepted count, which equals the decrease
/// in `remaining()`, and the [`Report`](Write::Report) the write produced.
/// `None` means nothing was accepted: the input is empty, or the sink
/// accepts no byte, such as a full fixed-size buffer or a composed budget
/// such as [`adapters::WriteLimit`] at its boundary, which
/// [`calls::write_all`] reports as zero progress. Waiting is `Pending`. `Pending` and `Err` leave
/// the cursor and accepted byte count unchanged. Acceptance does not imply
/// flushing or remote delivery; a sink that keeps accepted bytes hands them
/// on with [`Flush`]. Empty requests reach the host. The buffer
/// and options borrows last only for this poll.
#[nitori_call::capability(sync)]
pub trait Write<O>: nitori_call::ReceiverFamily {
    /// Failure reported by the sink.
    type Error;
    /// What one accepted segment produced, beyond its count; `()` for a
    /// sink that reports nothing. An adapter that forwards a sink names the
    /// sink's report.
    type Report;
    /// Try to accept one segment from the input with the supplied options.
    fn poll_write<'visit, Input: Buf + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
        input: &mut Input,
        options: &O,
    ) -> Poll<WriteResult<Self, O>>
    where
        Self: 'visit;
}

/// Hand every byte this sink layer accepted on to the layer below it, and
/// flush that layer too.
///
/// [`Write`] accepts bytes without implying that they were flushed or
/// delivered; a layer may keep accepted bytes, as
/// [`adapters::UnitWriteBuffer`] keeps them until a unit is full. `Ready(Ok(()))`
/// means every byte accepted before this poll left this layer and every
/// layer below it was flushed in turn, as `std::io::Write::flush` does. It
/// says nothing about remote delivery. A layer that keeps nothing flushes
/// the layer below it, and a layer with nothing below answers when its own
/// bytes are handed on. `Pending` waits, and the bytes handed on so far stay
/// handed on; `Err` reports why they could not be. Register the waker before
/// returning `Pending`.
///
/// A sink of items ([`SendItem`]) that keeps what it accepted hands its items
/// on here in the same way.
#[nitori_call::capability(sync)]
pub trait Flush: nitori_call::ReceiverFamily {
    /// Failure reported while flushing.
    type Error;
    /// Try to flush all previously accepted data.
    fn poll_flush<'visit>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), Self::Error>>
    where
        Self: 'visit;
}

/// Lend a writable region of the sink's own storage for the caller to fill,
/// and keep what was put there, as one segment of the stream that [`Write`]
/// writes with the options `O`.
///
/// In one poll the sink grants between one and `wanted` bytes, lends a
/// [`LentBuffer`] that holds at most the granted count, and calls `fill`
/// with it. `fill` puts a prefix into the buffer and returns [`Filled`]: its
/// value and the write options of the bytes it put. It can also give up
/// with its own `A`. The options are given when the bytes are kept, so the
/// grant does not depend on them. The sink then counts what it keeps from its
/// own storage, whatever `fill` reports, writes it with the options, and
/// returns the rest of the grant: [`LentOutcome::Kept`] reports the count, at
/// least one, the [`Report`](Write::Report) and the value. When no byte was
/// put, or the loan was broken, the sink keeps nothing, drops the options
/// and hands the value back in [`LentOutcome::NotKept`]. When `fill` gives
/// up, [`LentOutcome::GaveUp`], nothing is written, whatever it put into the
/// buffer.
///
/// `Ok(None)` means the sink accepts no byte, as [`Write`] answers `None`
/// to nonempty input: a full fixed-size buffer, or a composed budget such as
/// [`adapters::WriteLimit`] at its boundary. Waiting is `Pending`.
///
/// `fill` is called at most once per poll, and not at all on `Pending`,
/// `None` or `Err`, which write nothing; the sink drops it then. It cannot
/// await: a source it reads from polls synchronously, and a fill that would
/// wait gives up, keeping nothing. Register the waker before returning
/// `Pending`. There is no generated operation for this capability, since
/// `fill` lives for one poll; an operation calls `poll_write_lent` inside
/// the sink access's `poll_access`.
///
/// Every sink that lends also implements [`Write`] with the same options
/// type; neither is derived from the other. A source that can produce bytes
/// into a buffer, such as a [`Read`] source or a generator, pairs with this
/// capability, as a [`ReadChunk`] source pairs with [`Write`].
pub trait WriteLent<O>: Write<O> {
    /// The storage the sink lends, seen as a [`BufMut`], such as
    /// `&'l mut BytesMut` for the spare capacity at its end.
    type Buffer<'l>: BufMut;
    /// Try to lend space for up to `wanted` bytes to the fill callback.
    fn poll_write_lent<'visit, T, A, Fill>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
        wanted: NonZeroUsize,
        fill: Fill,
    ) -> Poll<WriteLentResult<Self, O, T, A>>
    where
        Self: 'visit,
        Fill: for<'l> FnOnce(&mut LentBuffer<Self::Buffer<'l>>) -> Result<Filled<T, O>, A>;
}

/// Receive discrete items, one per poll, such as datagrams.
///
/// `Some` delivers one whole item with its [`Metadata`](ReceiveItem::Metadata).
/// The item is owned and borrows nothing from this poll's host access.
/// `None` means the source ended normally: no further item will come, and
/// every later poll answers `None` again. It does not say that every item was
/// delivered, since a host may discard some, as when its queue is cleared. A
/// source that never ends normally answers no `None`. `Pending` and `Err`
/// consume no item, so an operation dropped while it waits loses none.
///
/// Register the waker before returning `Pending`. The host is not told when a
/// waiting operation is dropped, so the waker of that wait can stay
/// registered. A receiver keeps at most one, that of its latest wait: the next
/// poll replaces it, and a poll that answers or dropping the receiver
/// withdraws it. Where several receivers wait for the same items, an arrival,
/// a close and the end of the layer below therefore wake every one of them: a
/// single wake-up could go to a wait that no longer exists.
///
/// This capability is separate from [`Read`]: items keep their boundaries and
/// have no byte cursor. [`AtEnd`] is not required either, since a queue shared
/// by several receivers may be unable to tell whether another item will come.
#[nitori_call::capability(sync)]
pub trait ReceiveItem: nitori_call::ReceiverFamily {
    /// What one poll delivers.
    type Item;
    /// The attributes of one item, such as whether it arrived in 0-RTT; `()`
    /// for a source whose items have none. An adapter that forwards a source
    /// names the source's metadata.
    type Metadata;
    /// Why an item could not be received. A source that never fails uses `!`.
    type Error;
    /// Try to receive one item with its metadata.
    #[allow(clippy::type_complexity)]
    fn poll_receive_item<'visit>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Option<Value<Self::Item, Self::Metadata>>, Self::Error>>
    where
        Self: 'visit;
}

/// Accept one whole item of the type `Item`, sent with the options `O`.
///
/// `value` is the caller's slot. An item in it comes with a borrow of its
/// options, the [`metadata`](Value::metadata) of the [`Value`]; an empty slot
/// has none. An item is accepted whole or not at all: `Some` carries the
/// [`Report`](SendItem::Report) of the item this poll took out of the slot,
/// which is then empty. `Pending`, `Err` and `None` leave the slot as it was,
/// so an operation dropped while it waits leaves the item with the caller.
///
/// `None` means nothing was accepted: the slot was empty, or the sink accepts
/// no item, such as a composed budget at its boundary, which
/// [`calls::send`](fn@calls::send) reports as a failure. Waiting is
/// `Pending`. An empty request still reaches the host, which can report its
/// terminal error first, and it is never answered with `Some`.
///
/// Acceptance does not imply flushing or remote delivery; a sink that keeps
/// accepted items hands them on with [`Flush`]. The slot and options borrows
/// last only for this poll. Register the waker before returning `Pending`; it
/// is kept, replaced and withdrawn as [`ReceiveItem`] describes, and an event
/// that several senders wait for wakes every one of them.
///
/// A sink can implement this capability for several item and options types,
/// each with its own [`Error`](SendItem::Error) and
/// [`Report`](SendItem::Report). An adapter that forwards a sink forwards each
/// of them.
#[nitori_call::capability(sync)]
pub trait SendItem<Item, O>: nitori_call::ReceiverFamily {
    /// What one accepted item produced; `()` for a sink that reports nothing.
    /// An adapter that forwards a sink names the sink's report.
    type Report;
    /// Why the item cannot be accepted. A sink that never fails uses `!`.
    type Error;
    /// Try to send one complete item with the supplied options.
    #[allow(clippy::type_complexity)]
    fn poll_send_item<'visit>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
        value: &mut Option<Value<Item, &O>>,
    ) -> Poll<Result<Option<Self::Report>, Self::Error>>
    where
        Self: 'visit;
}

mod combine;
pub use combine::Combine;
mod ext;
pub use ext::*;
mod lent_buffer;
pub use lent_buffer::{Filled, LentBuffer, LentOutcome};
mod segment;
mod spare_capacity;
pub use segment::{ChunkSegment, LentSegment, ReadSegment, WriteSegment};
pub use spare_capacity::VecSpareCapacity;
mod value;
pub use value::Value;
mod write_unit;
pub use write_unit::{WithPayload, WithPayloadView, WriteUnit};

/// Implement a capability of a family whose view wraps a view of the family
/// `inner`: `pass` forwards each call to the inner view, which the view's
/// `get_pin_mut` gives; `with helper` calls the view's method `helper` with
/// the call's arguments and a closure that makes the call on the inner view,
/// so that the wrapper can adjust or observe it.
///
/// A family declares all capabilities of this crate at once with
/// [`declare_capabilities!`], which uses this macro for `pass` and `with`;
/// a capability the family implements itself (`own`) can use it directly.
/// For crates that build on this one; not a stable interface.
#[doc(hidden)]
#[macro_export]
macro_rules! forward {
    (@call pass; $host:ident, $cx:ident, ($($arg:expr),*), $closure:expr) => {
        ($closure)($host.get_pin_mut(), $cx, $($arg),*)
    };
    (@call with $h:ident; $host:ident, $cx:ident, ($($arg:expr),*), $closure:expr) => {
        $host.$h($cx, $($arg,)* $closure)
    };

    (Read for [$($g:tt)*] $fam:ty, inner $F:ty , Metadata = $meta:ty, $how:ident $($h:ident)? $(, Error = $error:ty)? $(, where [$($w:tt)*])?) => {
        impl<$($g)*> $crate::Read for $fam $(where $($w)*)? {
            type Error = $crate::declare_capabilities!(@or [$($error)?] <$F as $crate::Read>::Error);
            type Metadata = $meta;
            fn poll_read<'__nitori_io_forward_view, __NitoriIoForwardOutput: $crate::__private::bytes::BufMut + ?Sized>(
                host: ::core::pin::Pin<&mut Self::ReceiverView<'__nitori_io_forward_view>>,
                cx: &mut ::core::task::Context<'_>,
                output: &mut __NitoriIoForwardOutput,
            ) -> ::core::task::Poll<$crate::ReadResult<Self>>
            where
                Self: '__nitori_io_forward_view,
            {
                $crate::forward!(@call $how $($h)?; host, cx, (output),
                    |io, cx, output| <$F as $crate::Read>::poll_read(io, cx, output))
            }
        }
    };
    (ReadChunk for [$($g:tt)*] $fam:ty, inner $F:ty, $how:ident $($h:ident)? $(, where [$($w:tt)*])?) => {
        impl<$($g)*> $crate::ReadChunk for $fam $(where $($w)*)? {
            type Chunk = <$F as $crate::ReadChunk>::Chunk;
            fn poll_read_chunk<'__nitori_io_forward_view>(
                host: ::core::pin::Pin<&mut Self::ReceiverView<'__nitori_io_forward_view>>,
                cx: &mut ::core::task::Context<'_>,
                maximum: ::core::num::NonZeroUsize,
            ) -> ::core::task::Poll<$crate::ChunkResult<Self>>
            where
                Self: '__nitori_io_forward_view,
            {
                $crate::forward!(@call $how $($h)?; host, cx, (maximum),
                    |io, cx, maximum| <$F as $crate::ReadChunk>::poll_read_chunk(io, cx, maximum))
            }
        }
    };
    (Skip for [$($g:tt)*] $fam:ty, inner $F:ty, $how:ident $($h:ident)? $(, where [$($w:tt)*])?) => {
        impl<$($g)*> $crate::Skip for $fam $(where $($w)*)? {
            fn poll_skip<'__nitori_io_forward_view>(
                host: ::core::pin::Pin<&mut Self::ReceiverView<'__nitori_io_forward_view>>,
                cx: &mut ::core::task::Context<'_>,
                maximum: ::core::primitive::usize,
            ) -> ::core::task::Poll<::core::result::Result<::core::option::Option<::core::primitive::usize>, <Self as $crate::Read>::Error>>
            where
                Self: '__nitori_io_forward_view,
            {
                $crate::forward!(@call $how $($h)?; host, cx, (maximum),
                    |io, cx, maximum| <$F as $crate::Skip>::poll_skip(io, cx, maximum))
            }
        }
    };
    (AtEnd for [$($g:tt)*] $fam:ty, inner $F:ty, $how:ident $($h:ident)? $(, Error = $error:ty)? $(, where [$($w:tt)*])?) => {
        impl<$($g)*> $crate::AtEnd for $fam $(where $($w)*)? {
            type RemainderError = $crate::declare_capabilities!(@or [$($error)?] <$F as $crate::AtEnd>::RemainderError);
            fn poll_at_end<'__nitori_io_forward_view>(
                host: ::core::pin::Pin<&mut Self::ReceiverView<'__nitori_io_forward_view>>,
                cx: &mut ::core::task::Context<'_>,
            ) -> ::core::task::Poll<::core::result::Result<bool, Self::RemainderError>>
            where
                Self: '__nitori_io_forward_view,
            {
                $crate::forward!(@call $how $($h)?; host, cx, (),
                    |io, cx| <$F as $crate::AtEnd>::poll_at_end(io, cx))
            }
        }
    };
    (ExactLen for [$($g:tt)*] $fam:ty, inner $F:ty, $how:ident $($h:ident)? $(, where [$($w:tt)*])?) => {
        impl<$($g)*> $crate::ExactLen for $fam $(where $($w)*)? {
            type Length = <$F as $crate::ExactLen>::Length;
            fn poll_remaining_len<'__nitori_io_forward_view>(
                host: ::core::pin::Pin<&mut Self::ReceiverView<'__nitori_io_forward_view>>,
                cx: &mut ::core::task::Context<'_>,
            ) -> ::core::task::Poll<::core::result::Result<Self::Length, Self::RemainderError>>
            where
                Self: '__nitori_io_forward_view,
            {
                $crate::forward!(@call $how $($h)?; host, cx, (),
                    |io, cx| <$F as $crate::ExactLen>::poll_remaining_len(io, cx))
            }
        }
    };
    (Write<$O:ty> for [$($g:tt)*] $fam:ty, inner $F:ty, options $IO:ty, $how:ident $($h:ident)? $(, Error = $error:ty)? $(, where [$($w:tt)*])?) => {
        impl<$($g)*> $crate::Write<$O> for $fam $(where $($w)*)? {
            type Error = $crate::declare_capabilities!(@or [$($error)?] <$F as $crate::Write<$IO>>::Error);
            type Report = <$F as $crate::Write<$IO>>::Report;
            fn poll_write<'__nitori_io_forward_view, __NitoriIoForwardInput: $crate::__private::bytes::Buf + ?Sized>(
                host: ::core::pin::Pin<&mut Self::ReceiverView<'__nitori_io_forward_view>>,
                cx: &mut ::core::task::Context<'_>,
                input: &mut __NitoriIoForwardInput,
                options: &$O,
            ) -> ::core::task::Poll<$crate::WriteResult<Self, $O>>
            where
                Self: '__nitori_io_forward_view,
            {
                $crate::forward!(@call $how $($h)?; host, cx, (input, options),
                    |io, cx, input, options| <$F as $crate::Write<$IO>>::poll_write(io, cx, input, options))
            }
        }
    };
    (Flush for [$($g:tt)*] $fam:ty, inner $F:ty, $how:ident $($h:ident)? $(, Error = $error:ty)? $(, where [$($w:tt)*])?) => {
        impl<$($g)*> $crate::Flush for $fam $(where $($w)*)? {
            type Error = $crate::declare_capabilities!(@or [$($error)?] <$F as $crate::Flush>::Error);
            fn poll_flush<'__nitori_io_forward_view>(
                host: ::core::pin::Pin<&mut Self::ReceiverView<'__nitori_io_forward_view>>,
                cx: &mut ::core::task::Context<'_>,
            ) -> ::core::task::Poll<::core::result::Result<(), Self::Error>>
            where
                Self: '__nitori_io_forward_view,
            {
                $crate::forward!(@call $how $($h)?; host, cx, (),
                    |io, cx| <$F as $crate::Flush>::poll_flush(io, cx))
            }
        }
    };
    (ReceiveItem for [$($g:tt)*] $fam:ty, inner $F:ty , Metadata = $meta:ty, $how:ident $($h:ident)? $(, where [$($w:tt)*])?) => {
        impl<$($g)*> $crate::ReceiveItem for $fam $(where $($w)*)? {
            type Item = <$F as $crate::ReceiveItem>::Item;
            type Metadata = $meta;
            type Error = <$F as $crate::ReceiveItem>::Error;
            fn poll_receive_item<'__nitori_io_forward_view>(
                host: ::core::pin::Pin<&mut Self::ReceiverView<'__nitori_io_forward_view>>,
                cx: &mut ::core::task::Context<'_>,
            ) -> ::core::task::Poll<::core::result::Result<::core::option::Option<$crate::Value<Self::Item, Self::Metadata>>, Self::Error>>
            where
                Self: '__nitori_io_forward_view,
            {
                $crate::forward!(@call $how $($h)?; host, cx, (),
                    |io, cx| <$F as $crate::ReceiveItem>::poll_receive_item(io, cx))
            }
        }
    };
    // Only for a family that sends with the inner family's options: the slot
    // goes to the inner sink as it is.
    (SendItem<$Item:ty, $O:ty> for [$($g:tt)*] $fam:ty, inner $F:ty, $how:ident $($h:ident)? $(, where [$($w:tt)*])?) => {
        impl<$($g)*> $crate::SendItem<$Item, $O> for $fam $(where $($w)*)? {
            type Report = <$F as $crate::SendItem<$Item, $O>>::Report;
            type Error = <$F as $crate::SendItem<$Item, $O>>::Error;
            fn poll_send_item<'__nitori_io_forward_view>(
                host: ::core::pin::Pin<&mut Self::ReceiverView<'__nitori_io_forward_view>>,
                cx: &mut ::core::task::Context<'_>,
                value: &mut ::core::option::Option<$crate::Value<$Item, &$O>>,
            ) -> ::core::task::Poll<::core::result::Result<::core::option::Option<Self::Report>, Self::Error>>
            where
                Self: '__nitori_io_forward_view,
            {
                $crate::forward!(@call $how $($h)?; host, cx, (value),
                    |io, cx, value| <$F as $crate::SendItem<$Item, $O>>::poll_send_item(io, cx, value))
            }
        }
    };
    // Only for a family that lends the inner storage with the same options:
    // the fill goes to the inner sink as it is.
    (WriteLent<$O:ty> for [$($g:tt)*] $fam:ty, inner $F:ty, $how:ident $($h:ident)? $(, where [$($w:tt)*])?) => {
        impl<$($g)*> $crate::WriteLent<$O> for $fam $(where $($w)*)? {
            type Buffer<'__nitori_io_forward_loan> = <$F as $crate::WriteLent<$O>>::Buffer<'__nitori_io_forward_loan>;
            fn poll_write_lent<
                '__nitori_io_forward_view,
                __NitoriIoForwardValue,
                __NitoriIoForwardAbort,
                __NitoriIoForwardFill,
            >(
                host: ::core::pin::Pin<&mut Self::ReceiverView<'__nitori_io_forward_view>>,
                cx: &mut ::core::task::Context<'_>,
                wanted: ::core::num::NonZeroUsize,
                fill: __NitoriIoForwardFill,
            ) -> ::core::task::Poll<$crate::WriteLentResult<Self, $O, __NitoriIoForwardValue, __NitoriIoForwardAbort>>
            where
                Self: '__nitori_io_forward_view,
                __NitoriIoForwardFill: for<'__nitori_io_forward_loan> ::core::ops::FnOnce(
                    &mut $crate::LentBuffer<Self::Buffer<'__nitori_io_forward_loan>>,
                ) -> ::core::result::Result<
                    $crate::Filled<__NitoriIoForwardValue, $O>,
                    __NitoriIoForwardAbort,
                >,
            {
                $crate::forward!(@call $how $($h)?; host, cx, (wanted),
                    |io, cx, wanted| <$F as $crate::WriteLent<$O>>::poll_write_lent(io, cx, wanted, fill))
            }
        }
    };
}

/// Declare, for every capability of this crate, how a family whose view
/// wraps a view of the family `inner` offers it:
///
/// - `pass` forwards it to the inner view, and `with(helper)` through the
///   view's method `helper`, as [`forward!`] does; the inner family gets the
///   capability as a bound, and `where [...]` adds others; `Read` and
///   `ReceiveItem` take `Metadata = ...` when it is not the inner family's;
///   `Read`, `Write`, `AtEnd` and `Flush` accept `=> ErrorType` after the
///   helper (and metadata, if supplied) when it maps the inner error.
///   In a `Write` declaration, `__O` denotes the forwarded options type.
///   Sub-capabilities inherit the mapped error from their parent.
/// - `own`: the family implements it itself, by hand or with [`forward!`];
/// - `none`: the family does not offer it.
///
/// Leaving a capability out does not compile, so a capability added to this
/// crate makes every such family decide how it offers it, instead of being
/// forwarded unseen past what the family changes. Capabilities of other
/// crates are not declared here: the crate that defines one implements it
/// for the families it knows.
///
/// ```
/// # use core::marker::PhantomData;
/// # use nitori_call::ReceiverFamily;
/// struct Wrapper<F>(PhantomData<F>);
/// impl<F: ReceiverFamily> ReceiverFamily for Wrapper<F> {
///     type ReceiverView<'v> = F::ReceiverView<'v> where Self: 'v;
/// }
/// nitori_io::declare_capabilities!(for [F: ReceiverFamily] Wrapper<F>, inner F {
///     Read: own,
///     ReadChunk: own,
///     Skip: own,
///     AtEnd: own,
///     ExactLen: own,
///     Write: none,
///     WriteLent: none,
///     Flush: none,
///     ReceiveItem: none,
///     SendItem: none,
/// });
/// ```
///
/// Without `Flush`:
///
/// ```compile_fail,E0277
/// # use core::marker::PhantomData;
/// # use nitori_call::ReceiverFamily;
/// struct Wrapper<F>(PhantomData<F>);
/// impl<F: ReceiverFamily> ReceiverFamily for Wrapper<F> {
///     type ReceiverView<'v> = F::ReceiverView<'v> where Self: 'v;
/// }
/// nitori_io::declare_capabilities!(for [F: ReceiverFamily] Wrapper<F>, inner F {
///     Read: own,
///     ReadChunk: own,
///     Skip: own,
///     AtEnd: own,
///     ExactLen: own,
///     Write: none,
///     WriteLent: none,
///     ReceiveItem: none,
///     SendItem: none,
/// });
/// ```
///
/// For crates that build on this one; not a stable interface.
#[doc(hidden)]
#[macro_export]
macro_rules! declare_capabilities {
    (for [$($g:tt)*] $fam:ty, inner $F:ty { $($body:tt)* }) => {
        $crate::declare_capabilities!(@each [$($g)*] $fam, $F; $($body)*);
        const _: () = {
            #[allow(dead_code)]
            fn __check<$($g)*>() {
                $crate::__private::declared::all_declared::<$fam>();
            }
        };
    };
    // Insert generated types after the leading lifetime parameters. Keep
    // the rest intact, regardless of the number or length of its bounds.
    (@forward [$($lts:tt)*] [$(#[$attr:meta])* $lt:lifetime : $first:lifetime $(+ $more:lifetime)* $(+)? $(, $($rest:tt)*)?] $($tail:tt)*) => {
        $crate::declare_capabilities!(@forward
            [$($lts)* $(#[$attr])* $lt: $first $(+ $more)*,] [$($($rest)*)?] $($tail)*);
    };
    (@forward [$($lts:tt)*] [$(#[$attr:meta])* $lt:lifetime $(:)? $(, $($rest:tt)*)?] $($tail:tt)*) => {
        $crate::declare_capabilities!(@forward
            [$($lts)* $(#[$attr])* $lt,] [$($($rest)*)?] $($tail)*);
    };
    (@forward [$($lts:tt)*] [$($g:tt)*] $cap:ident<$($param:ident),+> $($tail:tt)*) => {
        $crate::forward!($cap<$($param),+> for [$($lts)* $($param,)+ $($g)*] $($tail)*);
    };
    (@each [$($g:tt)*] $fam:ty, $F:ty;) => {};
    // `own` and `none`: declared, nothing generated.
    (@each [$($g:tt)*] $fam:ty, $F:ty; $cap:ident: own$(, $($rest:tt)*)?) => {
        $crate::declare_capabilities!(@declare [$($g)*] $fam, $cap);
        $crate::declare_capabilities!(@each [$($g)*] $fam, $F; $($($rest)*)?);
    };
    (@each [$($g:tt)*] $fam:ty, $F:ty; $cap:ident: none$(, $($rest:tt)*)?) => {
        $crate::declare_capabilities!(@declare [$($g)*] $fam, $cap);
        $crate::declare_capabilities!(@each [$($g)*] $fam, $F; $($($rest)*)?);
    };
    (@each [$($g:tt)*] $fam:ty, $F:ty; Read: $how:ident $(($h:ident))? $(Metadata = $meta:ty)? $(=> $error:ty)? $(where [$($w:tt)*])?$(, $($rest:tt)*)?) => {
        $crate::declare_capabilities!(@declare [$($g)*] $fam, Read);
        $crate::forward!(Read for [$($g)*] $fam, inner $F,
            Metadata = $crate::declare_capabilities!(@or [$($meta)?] <$F as $crate::Read>::Metadata),
            $how $($h)? $(, Error = $error)?, where [$F: $crate::Read, $($($w)*)?]);
        $crate::declare_capabilities!(@each [$($g)*] $fam, $F; $($($rest)*)?);
    };
    (@each [$($g:tt)*] $fam:ty, $F:ty; Write: $how:ident $(($h:ident))? $(=> $error:ty)? $(where [$($w:tt)*])?$(, $($rest:tt)*)?) => {
        $crate::declare_capabilities!(@declare [$($g)*] $fam, Write);
        $crate::declare_capabilities!(@forward [] [$($g)*] Write<__O> $fam, inner $F, options __O,
            $how $($h)? $(, Error = $error)?, where [$F: $crate::Write<__O>, $($($w)*)?]);
        $crate::declare_capabilities!(@each [$($g)*] $fam, $F; $($($rest)*)?);
    };
    (@each [$($g:tt)*] $fam:ty, $F:ty; WriteLent: $how:ident $(($h:ident))? $(where [$($w:tt)*])?$(, $($rest:tt)*)?) => {
        $crate::declare_capabilities!(@declare [$($g)*] $fam, WriteLent);
        $crate::declare_capabilities!(@forward [] [$($g)*] WriteLent<__O> $fam, inner $F,
            $how $($h)?, where [$F: $crate::WriteLent<__O>, $($($w)*)?]);
        $crate::declare_capabilities!(@each [$($g)*] $fam, $F; $($($rest)*)?);
    };
    (@each [$($g:tt)*] $fam:ty, $F:ty; ReceiveItem: $how:ident $(($h:ident))? $(Metadata = $meta:ty)? $(where [$($w:tt)*])?$(, $($rest:tt)*)?) => {
        $crate::declare_capabilities!(@declare [$($g)*] $fam, ReceiveItem);
        $crate::forward!(ReceiveItem for [$($g)*] $fam, inner $F,
            Metadata = $crate::declare_capabilities!(@or [$($meta)?] <$F as $crate::ReceiveItem>::Metadata),
            $how $($h)?, where [$F: $crate::ReceiveItem, $($($w)*)?]);
        $crate::declare_capabilities!(@each [$($g)*] $fam, $F; $($($rest)*)?);
    };
    (@each [$($g:tt)*] $fam:ty, $F:ty; SendItem: $how:ident $(($h:ident))? $(where [$($w:tt)*])?$(, $($rest:tt)*)?) => {
        $crate::declare_capabilities!(@declare [$($g)*] $fam, SendItem);
        $crate::declare_capabilities!(@forward [] [$($g)*] SendItem<__Item, __O> $fam, inner $F,
            $how $($h)?, where [$F: $crate::SendItem<__Item, __O>, $($($w)*)?]);
        $crate::declare_capabilities!(@each [$($g)*] $fam, $F; $($($rest)*)?);
    };
    // The capabilities without parameters.
    (@each [$($g:tt)*] $fam:ty, $F:ty; $cap:ident: $how:ident $(($h:ident))? $(=> $error:ty)? $(where [$($w:tt)*])?$(, $($rest:tt)*)?) => {
        $crate::declare_capabilities!(@declare [$($g)*] $fam, $cap);
        $crate::forward!($cap for [$($g)*] $fam, inner $F,
            $how $($h)? $(, Error = $error)?, where [$F: $crate::$cap, $($($w)*)?]);
        $crate::declare_capabilities!(@each [$($g)*] $fam, $F; $($($rest)*)?);
    };
    (@declare [$($g:tt)*] $fam:ty, $cap:ident) => {
        impl<$($g)*> $crate::__private::declared::Declared<$crate::__private::declared::$cap> for $fam {}
    };
    (@or [$t:ty] $($default:tt)*) => { $t };
    (@or [] $($default:tt)*) => { $($default)* };
}

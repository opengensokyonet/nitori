//! Each adapter forwards the capabilities it does not change: a read limit
//! writes, a write limit reads, a metadata merger writes, an options mapping
//! reads, and all of them pass items through.
#![feature(impl_trait_in_assoc_type)]
use bytes::{BufMut as _, BytesMut};
use core::{
    fmt::Debug,
    marker::PhantomData,
    num::NonZeroUsize,
    pin::Pin,
    task::{Context, Poll, Waker},
};
use nitori_call::{Receiver, ReceiverAccess, ReceiverFamily, call};
use nitori_io::{
    Combine, Filled, LentOutcome, Value,
    adapters::{
        Chunked, FixedOptions, MappedOptions, MergedMetadata, ReadChunkSkip, ReadLimit, ReadSkip,
        WriteLimit,
    },
    calls::{ReadArrayError, WriteAllError},
    prelude::*,
};

mod item_hosts;
use item_hosts::{Arrival, ClosedError, Endpoint, Priority};

#[call(sync)]
async fn read_two<F: Read<Metadata: Combine>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<[u8; 2], ReadArrayError<F::Error>> {
    io.read_array::<2>().await.map(|read| read.value)
}

#[call(sync)]
async fn write_two<F: Write<(), Report: Combine>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<(), WriteAllError<<F as Write<()>>::Error>> {
    io.write_all(&b"ab"[..], ()).await.map(|_| ())
}

#[test]
fn a_read_limit_writes_without_counting() {
    let mut limited = ReadLimit::new(Vec::new(), 1usize);
    limited.sync_write_two_unpin().unwrap();
    assert_eq!(limited.quota(), &1);
    assert_eq!(limited.get_ref(), b"ab");
}

#[test]
fn a_write_limit_reads_without_counting() {
    let mut limited = WriteLimit::new(&b"abc"[..], 1);
    assert_eq!(limited.sync_read_two_unpin().unwrap(), *b"ab");
    assert_eq!(limited.get_ref(), &&b"c"[..]);
}

#[test]
fn a_metadata_merger_writes() {
    let mut merged = MergedMetadata::new(Vec::new(), ());
    merged.sync_write_two_unpin().unwrap();
    assert_eq!(merged.get_ref(), b"ab");
}

#[test]
fn an_options_mapping_reads() {
    let mut mapped = MappedOptions::new(&b"abc"[..], FixedOptions(()));
    assert_eq!(mapped.sync_read_two_unpin().unwrap(), *b"ab");
}

/// Lend `sink` for at most `wanted` bytes and put `bytes` in the grant:
/// the count the sink kept, if it kept any.
fn lend_bytes<S>(sink: &mut S, wanted: usize, bytes: &[u8]) -> Option<usize>
where
    S: Receiver + Unpin,
    S::Family: WriteLent<(), Report = ()>,
    <S::Family as Write<()>>::Error: Debug,
{
    let Poll::Ready(polled) = Pin::new(sink).poll_write_lent(
        &mut Context::from_waker(Waker::noop()),
        NonZeroUsize::new(wanted).unwrap(),
        |lent| {
            let granted = lent.granted().get();
            lent.buffer().put_slice(&bytes[..bytes.len().min(granted)]);
            Ok::<_, !>(Filled {
                value: (),
                options: (),
            })
        },
    ) else {
        panic!("a growable sink does not wait");
    };
    match polled.unwrap() {
        Some(LentOutcome::Kept(segment)) => Some(segment.count.get()),
        Some(_) => panic!("expected a kept segment"),
        None => None,
    }
}

#[test]
fn a_read_limit_lends_its_sink_without_counting() {
    let mut limited = ReadLimit::new(BytesMut::from(&b"xy"[..]), 1usize);
    assert_eq!(lend_bytes(&mut limited, 8, b"abc"), Some(3));
    assert_eq!(limited.quota(), &1);
    assert_eq!(&limited.get_ref()[..], b"xyabc");
}

#[test]
fn a_metadata_merger_lends_its_sink() {
    let mut merged = MergedMetadata::new(BytesMut::from(&b"xy"[..]), ());
    assert_eq!(lend_bytes(&mut merged, 8, b"abc"), Some(3));
    assert_eq!(&merged.get_ref()[..], b"xyabc");
}

#[call(sync)]
async fn query_end<F: AtEnd>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<bool, F::RemainderError> {
    io.at_end().await
}

#[call(sync)]
async fn query_len<F: ExactLen>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<F::Length, <F as AtEnd>::RemainderError> {
    io.remaining_len().await
}

#[test]
fn an_options_mapping_skips_and_answers_queries_on_its_source() {
    let mut mapped = MappedOptions::new(&b"abcd"[..], FixedOptions(()));
    assert_eq!(mapped.sync_query_len_unpin(), Ok(4));
    assert_eq!(mapped.sync_query_end_unpin(), Ok(false));
    assert_eq!(mapped.sync_skip_unpin(3usize), Ok(Some(3)));
    assert_eq!(mapped.get_ref(), &&b"d"[..]);
    assert_eq!(mapped.sync_query_len_unpin(), Ok(1));
    assert_eq!(mapped.sync_skip_unpin(3usize), Ok(Some(1)));
    assert_eq!(mapped.sync_query_end_unpin(), Ok(true));
    assert_eq!(mapped.sync_query_len_unpin(), Ok(0));
    assert_eq!(mapped.sync_skip_unpin(3usize), Ok(None));
}

#[test]
fn a_write_limit_skips_and_answers_queries_on_its_source() {
    let mut limited = WriteLimit::new(&b"abcd"[..], 1);
    assert_eq!(limited.sync_query_len_unpin(), Ok(4));
    assert_eq!(limited.sync_query_end_unpin(), Ok(false));
    assert_eq!(limited.sync_skip_unpin(3usize), Ok(Some(3)));
    assert_eq!(limited.get_ref(), &&b"d"[..]);
    assert_eq!(limited.sync_query_len_unpin(), Ok(1));
    assert_eq!(limited.sync_skip_unpin(3usize), Ok(Some(1)));
    assert_eq!(limited.sync_query_end_unpin(), Ok(true));
    assert_eq!(limited.sync_query_len_unpin(), Ok(0));
    assert_eq!(limited.sync_skip_unpin(3usize), Ok(None));
}

/// Receive one item and send it back, and one more to the end of the source.
#[call(sync)]
async fn return_item<F>(io: &mut impl ReceiverAccess<Family = F>) -> Arrival
where
    F: ReceiveItem<Item = Box<str>, Metadata = Arrival, Error = ClosedError>
        + SendItem<Box<str>, Priority, Report = usize, Error = ClosedError>,
{
    let item = io.receive_item().await.unwrap().unwrap();
    assert_eq!(io.send(item.value, Priority(2)).await.unwrap(), 1);
    assert_eq!(io.receive_item().await, Ok(None));
    item.metadata
}

/// Check that a wrapper of an [`Endpoint`] passes items through.
macro_rules! passes_items {
    ($($test:ident: |$io:ident| $wrapper:expr;)+) => {
        $(
            #[test]
            fn $test() {
                // Around the receiver.
                let mut endpoint = Endpoint::receiving(["ab"]);
                let $io = &mut endpoint;
                assert_eq!($wrapper.sync_return_item_unpin(), Arrival(vec![0]));
                assert_eq!(endpoint.sent, [("ab".into(), 2)]);

                // Around an access inside an operation, through a loan.
                #[call(sync)]
                async fn wrapped<F>($io: &mut impl ReceiverAccess<Family = F>) -> Arrival
                where
                    F: ReceiveItem<Item = Box<str>, Metadata = Arrival, Error = ClosedError>
                        + SendItem<Box<str>, Priority, Report = usize, Error = ClosedError>,
                {
                    return_item(&mut $wrapper).await
                }
                let mut endpoint = Endpoint::receiving(["ab"]);
                assert_eq!(endpoint.sync_wrapped_unpin(), Arrival(vec![0]));
                assert_eq!(endpoint.sent, [("ab".into(), 2)]);
            }
        )+
    };
}

passes_items! {
    a_spent_read_limit_passes_items: |io| ReadLimit::new(io, 0usize);
    a_spent_write_limit_passes_items: |io| WriteLimit::new(io, 0);
    a_read_skip_passes_items: |io| ReadSkip::new(io);
    a_read_chunk_skip_passes_items: |io| ReadChunkSkip::new(io);
}

/// `Chunked` wraps receivers only.
#[test]
fn a_chunked_source_passes_items() {
    let mut chunked = Chunked::new(Endpoint::receiving(["ab"]), NonZeroUsize::MIN);
    assert_eq!(chunked.sync_return_item_unpin(), Arrival(vec![0]));
    assert_eq!(chunked.get_ref().sent, [("ab".into(), 2)]);
}

#[test]
fn an_options_mapping_receives_items() {
    let mut mapped = MappedOptions::new(Endpoint::receiving(["ab"]), FixedOptions(()));
    let item = mapped.sync_receive_item_unpin().unwrap().unwrap();
    assert_eq!((&*item.value, item.metadata), ("ab", Arrival(vec![0])));
}

#[test]
fn a_metadata_merger_sends_items() {
    let mut merged = MergedMetadata::new(Endpoint::new(), Arrival::default());
    assert_eq!(
        merged
            .sync_send_unpin(Box::from("ab"), Priority(3))
            .unwrap(),
        1
    );
    assert_eq!(merged.get_ref().sent, [("ab".into(), 3)]);
}

pin_project_lite::pin_project! {
    /// A sink, or with `N = &mut usize` a view of one, that counts the items
    /// it accepts through a helper of the view.
    struct CountedSends<IO, N> {
        #[pin]
        io: IO,
        accepted: N,
    }
}

impl<IO> CountedSends<IO, &mut usize> {
    fn poll_send_item_with<Item, O, R, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        value: &mut Option<Value<Item, &O>>,
        send: impl FnOnce(
            Pin<&mut IO>,
            &mut Context<'_>,
            &mut Option<Value<Item, &O>>,
        ) -> Poll<Result<Option<R>, E>>,
    ) -> Poll<Result<Option<R>, E>> {
        let this = self.project();
        let polled = send(this.io, cx, value);
        if let Poll::Ready(Ok(Some(_))) = polled {
            **this.accepted += 1;
        }
        polled
    }
}

struct CountingSends<F>(PhantomData<F>);
impl<F: ReceiverFamily> ReceiverFamily for CountingSends<F> {
    type ReceiverView<'v>
        = CountedSends<F::ReceiverView<'v>, &'v mut usize>
    where
        Self: 'v;
}
impl<R: Receiver> Receiver for CountedSends<R, usize> {
    type Family = CountingSends<R::Family>;
    fn view<'v>(self: Pin<&'v mut Self>) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        Self::Family: 'v,
    {
        let this = self.project();
        CountedSends {
            io: this.io.view(),
            accepted: this.accepted,
        }
    }
}
nitori_io::declare_capabilities!(for [F: ReceiverFamily] CountingSends<F>, inner F {
    Read: none,
    ReadChunk: none,
    Skip: none,
    AtEnd: none,
    ExactLen: none,
    Write: none,
    WriteLent: none,
    Flush: none,
    ReceiveItem: none,
    SendItem: with(poll_send_item_with),
});

#[test]
fn a_wrapper_observes_the_items_sent_through_its_helper() {
    let mut counted = CountedSends {
        io: Endpoint::new(),
        accepted: 0,
    };
    assert_eq!(
        counted
            .sync_send_unpin(Box::from("ab"), Priority(2))
            .unwrap(),
        1
    );
    assert_eq!(counted.accepted, 1);
    assert_eq!(counted.io.sent, [("ab".into(), 2)]);

    counted.io.full = true;
    let mut slot = Some(Value {
        value: Box::from("cd"),
        metadata: &Priority(3),
    });
    assert_eq!(counted.sync_send_item_unpin(&mut slot), Ok(None));
    assert_eq!(&*slot.unwrap().value, "cd");
    assert_eq!(counted.accepted, 1);
}

#[test]
fn a_borrowed_family_can_forward_generic_capabilities() {
    struct Borrowed<'v, I>(PhantomData<&'v I>);
    pin_project_lite::pin_project! {
        struct View<V> {
            #[pin]
            inner: V,
        }
    }
    impl<V> View<V> {
        fn get_pin_mut(self: Pin<&mut Self>) -> Pin<&mut V> {
            self.project().inner
        }
    }
    impl<I: ReceiverFamily> ReceiverFamily for Borrowed<'_, I> {
        type ReceiverView<'a>
            = View<I::ReceiverView<'a>>
        where
            Self: 'a;
    }
    nitori_io::declare_capabilities!(for ['v, I: ReceiverFamily + 'v,] Borrowed<'v, I>, inner I {
        Read: pass,
        ReadChunk: pass,
        Skip: pass,
        AtEnd: pass,
        ExactLen: pass,
        Write: pass,
        WriteLent: pass,
        Flush: pass,
        ReceiveItem: pass,
        SendItem: pass,
    });

    struct Fixed;
    impl ReceiverFamily for Fixed {
        type ReceiverView<'v> = View<nitori_call::DirectView<'v, Vec<u8>>>;
    }
    nitori_io::declare_capabilities!(for [] Fixed, inner nitori_call::Direct<Vec<u8>> {
        Read: none,
        ReadChunk: none,
        Skip: none,
        AtEnd: none,
        ExactLen: none,
        Write: pass,
        WriteLent: none,
        Flush: none,
        ReceiveItem: none,
        SendItem: none,
    });

    fn writes<W: Write<()>>() {}
    writes::<Fixed>();
    writes::<Borrowed<'_, nitori_call::Direct<Vec<u8>>>>();
}

#[test]
fn bounded_lifetimes_precede_generated_capability_parameters() {
    fn writes<W: Write<()> + WriteLent<()>>() {}
    fn sends<S: SendItem<u32, ()>>() {}

    macro_rules! check {
        ([$($generics:tt)*] $($lt:lifetime),+) => {{
            struct Borrowed<$($lt,)+ F>(PhantomData<($(&$lt (),)+ F)>);
            impl<$($lt,)+ F: ReceiverFamily> ReceiverFamily for Borrowed<$($lt,)+ F> {
                type ReceiverView<'view> = nitori_call::DirectView<'view, F::ReceiverView<'view>>
                where
                    Self: 'view;
            }
            nitori_io::declare_capabilities!(for [$($generics)*] Borrowed<$($lt,)+ F>, inner F {
                Read: none,
                ReadChunk: none,
                Skip: none,
                AtEnd: none,
                ExactLen: none,
                Write: pass,
                WriteLent: pass,
                Flush: none,
                ReceiveItem: none,
                SendItem: pass,
            });
            writes::<Borrowed<nitori_call::Direct<Vec<u8>>>>();
            sends::<Borrowed<Endpoint>>();
        }};
    }

    check!(['v: 'static, F: ReceiverFamily + 'v,] 'v);
    check!(['a, 'b: 'a, F: ReceiverFamily] 'a, 'b);
    check!(['a: 'b + 'c, 'b, 'c, F: ReceiverFamily] 'a, 'b, 'c);
    check!(['a: 'b +, 'b, F: ReceiverFamily] 'a, 'b);
    check!(['a:, F: ReceiverFamily] 'a);
}

#[test]
fn long_bounds_do_not_consume_the_macro_recursion_limit() {
    trait Flag<const N: usize> {}
    struct Wrapper<F>(PhantomData<F>);
    impl<F: ReceiverFamily> ReceiverFamily for Wrapper<F> {
        type ReceiverView<'v>
            = nitori_call::DirectView<'v, F::ReceiverView<'v>>
        where
            Self: 'v;
    }
    nitori_io::declare_capabilities!(for [
        F: ReceiverFamily
            + Flag<0> + Flag<1> + Flag<2> + Flag<3> + Flag<4>
            + Flag<5> + Flag<6> + Flag<7> + Flag<8> + Flag<9>
            + Flag<10> + Flag<11> + Flag<12> + Flag<13> + Flag<14>
            + Flag<15> + Flag<16> + Flag<17> + Flag<18> + Flag<19>
            + Flag<20> + Flag<21> + Flag<22> + Flag<23> + Flag<24>
            + Flag<25> + Flag<26> + Flag<27> + Flag<28> + Flag<29>
    ] Wrapper<F>, inner F {
        Read: own,
        ReadChunk: own,
        Skip: own,
        AtEnd: own,
        ExactLen: own,
        Write: pass,
        WriteLent: none,
        Flush: none,
        ReceiveItem: none,
        SendItem: none,
    });
}

#[test]
fn forwarding_methods_do_not_shadow_the_wrappers_parameters() {
    struct Borrowed<'v, I>(PhantomData<&'v I>);
    impl<I: ReceiverFamily> ReceiverFamily for Borrowed<'_, I> {
        type ReceiverView<'a>
            = nitori_call::DirectView<'a, I::ReceiverView<'a>>
        where
            Self: 'a;
    }

    nitori_io::forward!(Write<()> for [__Input: Write<()> + 'static]
        Borrowed<'static, __Input>, inner __Input, options (), pass);
    nitori_io::forward!(Read for ['__nitori_view, __Output: Read + '__nitori_view]
        Borrowed<'__nitori_view, __Output>, inner __Output, Metadata = __Output::Metadata, pass);
    nitori_io::forward!(Skip for ['view, __Maximum: Skip + 'view]
        Borrowed<'view, __Maximum>, inner __Maximum, pass);
    nitori_io::forward!(Write<bool> for ['view, Input: Write<bool> + 'view]
        Borrowed<'view, Input>, inner Input, options bool, pass);
    nitori_io::forward!(WriteLent<bool> for ['__nitori_loan, __Fill: WriteLent<bool> + '__nitori_loan]
        Borrowed<'__nitori_loan, __Fill>, inner __Fill, pass);

    fn writes<W: Write<()>>() {}
    writes::<Borrowed<'static, nitori_call::Direct<Vec<u8>>>>();
}

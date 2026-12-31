//! Downstream const checks require no feature attributes.
use nitori_hetero::{List, Sum};
use nitori_tlv::{
    ClaimedValues, ClosedType, OpenType, ReadHeaderError, TlvHeader, TypeField, TypePart, TypeSet,
    UnclaimedTypeError,
};

#[derive(Debug, PartialEq)]
struct Tag<const N: u16>;
impl<const N: u16> TypeField for Tag<N> {
    type Raw = u16;
    type Error = ();
    fn to_raw(&self) -> u16 {
        N
    }
    fn try_from_raw(raw: u16) -> Result<Self, ()> {
        if raw == N { Ok(Self) } else { Err(()) }
    }
}
impl<const N: u16> TypePart<u16> for Tag<N> {
    type Type = Self;
    const CLAIMED: ClaimedValues<u16> = ClaimedValues::new(&[core::ops::RangeInclusive::new(N, N)]);
}
type Set = List![
    Tag<1>,
    Tag<2>,
    Tag<3>,
    Tag<4>,
    Tag<5>,
    Tag<6>,
    Tag<7>,
    Tag<8>
];
const _: () = assert!(<Set as TypeSet<u16>>::CLAIMS_VALID);
const _: () = assert!(Set::CLAIMED.contains(8));
const _: () = assert!(Set::CLAIMED.excludes(&(9..=u16::MAX)));
const _: () = assert!(!Set::CLAIMED.is_disjoint(&ClaimedValues::Ranges(&[8..=11, 15..=18])));
const _: () = assert!(
    !<List![
        Tag<1>,
        Tag<2>,
        Tag<3>,
        Tag<4>,
        Tag<5>,
        Tag<6>,
        Tag<7>,
        Tag<1>
    ] as TypeSet<u16>>::CLAIMS_VALID
);

#[test]
fn sums_recognize_each_segment_and_preserve_unknowns() {
    type Closed = <Set as TypeSet<u16>>::Type;
    type Open = OpenType<Closed, u16>;
    for raw in 1..=8 {
        let value = Closed::try_from_raw(raw).unwrap();
        assert_eq!(value.to_raw(), raw);
        assert_eq!(Open::try_from_raw(raw), Ok(OpenType::Known(value)));
    }
    assert_eq!(Closed::try_from_raw(9).unwrap_err().raw, 9);
    assert_eq!(Open::try_from_raw(9), Ok(OpenType::Unknown(9)));
    assert_eq!(
        OpenType::<Sum![], u16>::try_from_raw(1),
        Ok(OpenType::Unknown(1))
    );
    let _: Sum![Tag<2>, Tag<1>] =
        <List![Tag<2>, Tag<1>] as TypeSet<u16>>::Type::try_from_raw(1).unwrap();
}

#[test]
fn a_separate_marker_can_contribute_an_uninterpreted_field() {
    struct Raw;
    impl TypePart<u16> for Raw {
        type Type = u16;
        const CLAIMED: ClaimedValues<u16> = <u16 as TypePart<u16>>::CLAIMED;
    }
    type Fields = List![Empty, Raw];
    for value in [0, 1, u16::MAX] {
        assert!(Fields::CLAIMED.contains(value));
        assert_eq!(decode_closed::<Fields>(value).unwrap().to_raw(), value);
    }
    type Bytes = List![[u8; 1]];
    assert!(Bytes::CLAIMED.contains([255]));
    assert_eq!(
        <Bytes as TypeSet<[u8; 1]>>::Type::try_from_raw([42])
            .unwrap()
            .to_raw(),
        [42]
    );
}

#[test]
fn two_full_segments_preserve_slots_and_dispatch_order() {
    use nitori_hetero::sum::Sum7;

    type Parts = List![
        Tag<14>,
        Tag<13>,
        Tag<12>,
        Tag<11>,
        Tag<10>,
        Tag<9>,
        Tag<8>,
        Tag<7>,
        Tag<6>,
        Tag<5>,
        Tag<4>,
        Tag<3>,
        Tag<2>,
        Tag<1>
    ];
    type Field = <Parts as TypeSet<u16>>::Type;
    for raw in 1..=14 {
        assert!(Parts::CLAIMED.contains(raw));
        let field = Field::try_from_raw(raw).unwrap();
        assert_eq!(field.to_raw(), raw);
        assert_eq!(decode_open::<Parts>(raw), OpenType::Known(field));
    }
    assert_eq!(Field::try_from_raw(14), Ok(Sum7::V0(Tag::<14>)));
    assert_eq!(Field::try_from_raw(8), Ok(Sum7::V6(Tag::<8>)));
    assert_eq!(Field::try_from_raw(7), Ok(Sum7::Next(Sum7::V0(Tag::<7>))));
    assert_eq!(Field::try_from_raw(1), Ok(Sum7::Next(Sum7::V6(Tag::<1>))));
    assert_eq!(Field::try_from_raw(0), Err(UnclaimedTypeError { raw: 0 }));
    assert_eq!(decode_open::<Parts>(0), OpenType::Unknown(0));
}

enum Empty {}
impl TypeField for Empty {
    type Raw = u16;
    type Error = ();
    fn to_raw(&self) -> u16 {
        match *self {}
    }
    fn try_from_raw(_: u16) -> Result<Self, ()> {
        Err(())
    }
}
impl TypePart<u16> for Empty {
    type Type = Self;
    const CLAIMED: ClaimedValues<u16> = ClaimedValues::NONE;
}
const _: () = assert!(<List![Tag<2>, Empty, Tag<1>] as TypeSet<u16>>::CLAIMS_VALID);

#[test]
fn empty_parts_and_reversed_ranges_add_no_claims() {
    type WithEmpty = <List![Tag<2>, Empty, Tag<1>] as TypeSet<u16>>::Type;
    assert_eq!(WithEmpty::try_from_raw(1).unwrap().to_raw(), 1);
    assert_eq!(WithEmpty::try_from_raw(2).unwrap().to_raw(), 2);
    assert!(WithEmpty::try_from_raw(0).is_err());
    const RANGES: ClaimedValues<u16> =
        ClaimedValues::new(&[core::ops::RangeInclusive::new(7, 3), 10..=12]);
    assert!(RANGES.excludes(&(3..=7)));
    assert!(!RANGES.excludes(&(12..=13)));
    assert!(RANGES.excludes(&core::ops::RangeInclusive::new(13, 10)));
}

fn decode_open<L: TypeSet<u16>>(raw: u16) -> OpenType<L::Type, u16> {
    OpenType::try_from_raw(raw).unwrap()
}

fn decode_closed<L: TypeSet<u16>>(
    raw: u16,
) -> Result<ClosedType<L::Type, u16>, UnclaimedTypeError<u16>> {
    ClosedType::try_from_raw(raw)
}

fn ready<F: core::future::Future>(future: F) -> F::Output {
    let mut future = core::pin::pin!(future);
    let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
    match future.as_mut().poll(&mut cx) {
        core::task::Poll::Ready(out) => out,
        core::task::Poll::Pending => panic!("unexpected pending"),
    }
}

#[derive(Debug, PartialEq)]
struct ByteTag<const N: u8>;
impl<const N: u8> TypeField for ByteTag<N> {
    type Raw = [u8; 1];
    type Error = ();
    fn to_raw(&self) -> [u8; 1] {
        [N]
    }
    fn try_from_raw(raw: [u8; 1]) -> Result<Self, ()> {
        if raw == [N] { Ok(Self) } else { Err(()) }
    }
}
impl<const N: u8> TypePart<[u8; 1]> for ByteTag<N> {
    type Type = Self;
    const CLAIMED: ClaimedValues<[u8; 1]> = ClaimedValues::new(&[[N]..=[N]]);
}
type ByteSet = List![
    ByteTag<1>,
    ByteTag<2>,
    ByteTag<3>,
    ByteTag<4>,
    ByteTag<5>,
    ByteTag<6>,
    ByteTag<7>,
    ByteTag<8>
];
const _: () = assert!(<ByteSet as TypeSet<[u8; 1]>>::CLAIMS_VALID);

type ClosedHeader<L> = TlvHeader<ClosedType<<L as TypeSet<[u8; 1]>>::Type, [u8; 1]>, [u8; 1]>;
type ClosedHeaderError = ReadHeaderError<
    nitori_io::calls::ReadArrayError<!>,
    nitori_io::calls::ReadArrayError<!>,
    UnclaimedTypeError<[u8; 1]>,
    TlvHeader<[u8; 1], [u8; 1]>,
>;

fn decode_header_closed<L: TypeSet<[u8; 1]>>(
    bytes: &[u8],
) -> Result<ClosedHeader<L>, ClosedHeaderError> {
    use nitori_codec::DecodeFrom as _;
    ready(
        TlvHeader::<ClosedType<L::Type, [u8; 1]>, [u8; 1]>::decode_from(nitori_call::DirectAccess(
            bytes,
        )),
    )
}

fn decode_header_open<L: TypeSet<[u8; 1]>>(
    bytes: &[u8],
) -> TlvHeader<OpenType<L::Type, [u8; 1]>, [u8; 1]> {
    use nitori_codec::DecodeFrom as _;
    ready(
        TlvHeader::<OpenType<L::Type, [u8; 1]>, [u8; 1]>::decode_from(nitori_call::DirectAccess(
            bytes,
        )),
    )
    .unwrap()
}

#[test]
fn generic_sets_support_open_and_closed_interpretations() {
    use nitori_hetero::list::List0;
    assert_eq!(decode_open::<List0>(1), OpenType::Unknown(1));
    assert_eq!(decode_closed::<List0>(1).unwrap_err().raw, 1);
    assert_eq!(decode_open::<Set>(9), OpenType::Unknown(9));
    let known: Sum![
        Tag<1>,
        Tag<2>,
        Tag<3>,
        Tag<4>,
        Tag<5>,
        Tag<6>,
        Tag<7>,
        Tag<8>
    ] = decode_closed::<Set>(8).unwrap().into_inner();
    assert_eq!(decode_open::<Set>(8), OpenType::Known(known));

    // Generic TlvHeader::decode_from over both List0 and 8-part segmented ByteSet.
    assert!(matches!(
        decode_header_closed::<List0>(&[8, 0]),
        Err(ReadHeaderError::InvalidType { source, .. }) if source.raw == [8]
    ));
    assert_eq!(
        decode_header_open::<List0>(&[8, 0]).r#type.value,
        OpenType::Unknown([8])
    );
    let decoded = decode_header_closed::<ByteSet>(&[8, 0]).unwrap();
    assert_eq!(decoded.r#type.value.to_raw(), [8]);
    assert!(matches!(
        decode_header_closed::<ByteSet>(&[9, 0]),
        Err(ReadHeaderError::InvalidType { source, .. }) if source.raw == [9]
    ));
    assert_eq!(
        decode_header_open::<ByteSet>(&[9, 0]).r#type.value,
        OpenType::Unknown([9])
    );

    // ClosedType imposes no Copy/Debug/Eq/Ord/Hash bounds on K.
    struct OpaqueKey;
    fn assert_traits<
        T: Clone + Copy + core::fmt::Debug + PartialEq + Eq + PartialOrd + Ord + core::hash::Hash,
    >() {
    }
    assert_traits::<ClosedType<u8, OpaqueKey>>();
}

const LIMITS: ClaimedValues<u16> = ClaimedValues::Ranges(&[0..=0, u16::MAX..=u16::MAX]);
const LEFT: ClaimedValues<u16> = ClaimedValues::Ranges(&[core::ops::RangeInclusive::new(1, 3)]);
const RIGHT: ClaimedValues<u16> = ClaimedValues::Ranges(&[core::ops::RangeInclusive::new(4, 5)]);
const _: () = assert!(LIMITS.contains(0) && LIMITS.contains(u16::MAX));
const _: () = assert!(LIMITS.excludes(&(1..=65534)));
const _: () = assert!(LEFT.is_disjoint(&RIGHT) && RIGHT.is_disjoint(&LEFT));
const _: () = assert!(!LEFT.excludes(&(3..=4)) && !RIGHT.excludes(&(3..=4)));

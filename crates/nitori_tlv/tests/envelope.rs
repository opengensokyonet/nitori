//! Exercise both payload modes using a single-byte type and a two-byte length.
#![feature(impl_trait_in_assoc_type)]
use core::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};
use nitori_call::{DirectAccess, IntoReceiverAccess, ReceiverAccess, call};
use nitori_codec::{
    BoundedPayload,
    payload::{DecodeToEndError, EncodePayloadError},
    prelude::*,
    staged::MapIo,
};
use nitori_io::{
    Combine, KnownLen, Read, Value, Write,
    calls::{ReadArrayError, WriteArrayError},
};
use nitori_tlv::*;

fn ready<T>(f: impl Future<Output = T>) -> T {
    let Poll::Ready(value) = pin!(f).poll(&mut Context::from_waker(Waker::noop())) else {
        panic!("memory IO waited")
    };
    value
}

#[derive(Debug, PartialEq, Clone, Copy)]
struct Kind;
impl TypeField for Kind {
    type Raw = [u8; 1];
    type Error = UnclaimedTypeError<[u8; 1]>;
    fn to_raw(&self) -> Self::Raw {
        [1]
    }
    fn try_from_raw([n]: Self::Raw) -> Result<Self, Self::Error> {
        if n == 1 {
            Ok(Self)
        } else {
            Err(UnclaimedTypeError { raw: [n] })
        }
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
struct Size(u16);
impl PayloadLen for Size {
    type Length = u16;
    fn payload_len(&self) -> u16 {
        self.0
    }
}
impl TryFrom<usize> for Size {
    type Error = core::num::TryFromIntError;
    fn try_from(value: usize) -> Result<Self, Self::Error> {
        u16::try_from(value).map(Self)
    }
}
impl<'x, S: ReceiverAccess<Family: Read<Metadata = ()>>> DecodeOn<&'x mut S> for Size {
    type Error = ReadArrayError<<S::Family as Read>::Error>;
    type DecodingOn = impl Future<Output = Result<Self, Self::Error>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move { Ok(Size(u16::from_be_bytes(io.decode::<[u8; 2]>().await?))) }
    }
}
macro_rules! field {
    ($t:ty, $n:literal, $bytes:expr) => {
        impl KnownLen for $t {
            type Length = usize;
            fn known_len(&self) -> usize {
                $n
            }
        }
        impl<'x, S: ReceiverAccess<Family: Write<(), Report: Combine>>> EncodeOn<&'x mut S> for $t {
            type Error = WriteArrayError<<S::Family as Write<()>>::Error>;
            type Output = <S::Family as Write<()>>::Report;
            type EncodingOn = impl Future<Output = Result<Self::Output, Self::Error>>;
            fn encode_on(self, io: &'x mut S) -> Self::EncodingOn {
                async move { ($bytes)(self).encode_into(io).await }
            }
        }
    };
}
field!(Kind, 1, |kind: Kind| kind.to_raw());
field!(Size, 2, |size: Size| size.0.to_be_bytes());

#[test]
fn staged_whole_and_encode_agree() {
    let bytes = &b"\x01\0\x03abc!"[..];
    let mut source = DirectAccess(bytes);
    let value = ready(Tlv::<Kind, Size, [u8; 3]>::decode_from(&mut source)).unwrap();
    assert_eq!(source.0, b"!");
    assert_eq!(value.known_len(), 6);
    let staged = ready(Tlv::<Kind, Size, BoundedPayload<_, u16>>::decode_from(
        DirectAccess(bytes),
    ))
    .unwrap();
    assert_eq!(staged.header, value.header);
    let mut body = staged.map_io(|io| io.0).payload;
    assert_eq!(body.remaining(), 3);
    assert_eq!(ready(body.decode::<[u8; 1], _>()).unwrap(), [b'a']);
    assert_eq!(ready(body.finish()).unwrap(), source.0);
    let mut output = DirectAccess(Vec::new());
    assert_eq!(
        ready(value.encode_into(&mut output)).unwrap(),
        TlvOutput {
            header: (),
            payload: ()
        }
    );
    assert_eq!(output.0, &bytes[..6]);
}

#[test]
fn raw_header_is_complete_before_conversion() {
    type Header = TlvHeader<Kind, Size>;
    let mut source = DirectAccess(&b"\0\0\x03xyz"[..]);
    let error = ready(Header::decode_from(&mut source)).unwrap_err();
    assert!(
        core::error::Error::source(&error)
            .unwrap()
            .is::<UnclaimedTypeError<[u8; 1]>>()
    );
    let ReadHeaderError::InvalidType { header, .. } = error else {
        panic!()
    };
    assert_eq!(header.r#type.value, [0]);
    assert_eq!(header.length.value, Size(3));
    assert_eq!(source.0, b"xyz");
    assert!(
        matches!(ready(Header::decode_from(DirectAccess(&b"\0\0"[..]))),Err(ReadHeaderError::Length { source }) if source.completed()==1)
    );
    assert!(
        matches!(ready(Header::decode_from(DirectAccess(&b""[..]))),Err(ReadHeaderError::Type { source }) if source.completed()==0)
    );
}

#[test]
fn whole_requires_exact_consumption() {
    let mut source = DirectAccess(&b"\x01\0\x03abc!"[..]);
    let error = ready(Tlv::<Kind, Size, [u8; 2]>::decode_from(&mut source)).unwrap_err();
    assert!(
        matches!(error,DecodeTlvError::Payload { source:DecodeToEndError::Unread {left} } if left.get()==1)
    );
    assert_eq!(source.0, b"c!");
}

#[test]
fn write_budget_distinguishes_short_from_overlong() {
    let value = Tlv::<_, Size, _>::new(Kind, *b"ab").unwrap();
    let mut sink = DirectAccess(Vec::new());
    let short = ready(value.map_payload(|_| *b"a").encode_into(&mut sink)).unwrap_err();
    assert!(
        matches!(short,EncodeTlvError::Payload {source: EncodePayloadError::ShortPayload {source}} if source.missing().get()==1)
    );
    assert_eq!(sink.0, b"\x01\0\x02a");
    sink.0.clear();
    let long = ready(value.map_payload(|_| *b"abc").encode_into(&mut sink)).unwrap_err();
    assert!(
        matches!(long,EncodeTlvError::Payload {source: EncodePayloadError::Value {source}} if source.completed()==2)
    );
    assert_eq!(sink.0, b"\x01\0\x02ab");
}

#[test]
fn constructors_and_total_width() {
    let bytes = vec![0; usize::from(u16::MAX) + 1];
    let at_limit = &bytes[..usize::from(u16::MAX)];
    let value = Tlv::<_, Size, _>::new(Kind, at_limit).unwrap();
    assert_eq!(value.known_len(), u128::from(u16::MAX) + 3);
    let measured = ready(Tlv::<_, Size, _>::new_async(
        Kind,
        at_limit.into_receiver_access(),
    ))
    .unwrap();
    assert_eq!(value.header, measured.header);
    assert_eq!(value.into_receiver_access().0.payload, at_limit);
    assert!(matches!(
        Tlv::<_, Size, _>::new(Kind, bytes.as_slice()),
        Err(NewTlvError::Length { .. })
    ));
    assert!(matches!(
        ready(Tlv::<_, Size, _>::new_async(
            Kind,
            bytes.as_slice().into_receiver_access()
        )),
        Err(NewTlvError::Length { .. })
    ));
}

#[test]
fn rejected_reinterpretation_keeps_metadata_and_payload() {
    #[derive(Debug, PartialEq, Eq, Clone, Copy, snafu::Snafu)]
    enum RejectionError {
        Unrecognized,
        Changed,
    }
    #[derive(Debug)]
    struct Other;
    impl TypeField for Other {
        type Raw = [u8; 1];
        type Error = RejectionError;
        fn to_raw(&self) -> Self::Raw {
            [0]
        }
        fn try_from_raw(raw: Self::Raw) -> Result<Self, Self::Error> {
            match raw {
                [0] => Ok(Self),
                [1] => Err(RejectionError::Changed),
                _ => Err(RejectionError::Unrecognized),
            }
        }
    }
    let header = TlvHeader {
        r#type: Value {
            value: [2],
            metadata: 3,
        },
        length: Value {
            value: Size(1),
            metadata: 4,
        },
    };
    let rejection = header.try_into_type::<Other>().unwrap_err();
    assert_eq!(rejection.original, header);
    assert_eq!(rejection.source, RejectionError::Unrecognized);
    assert_eq!(rejection.to_string(), "could not change type field");
    assert_eq!(
        core::error::Error::source(&rejection)
            .unwrap()
            .downcast_ref::<RejectionError>(),
        Some(&RejectionError::Unrecognized)
    );
    let value = Tlv {
        header: TlvHeader {
            r#type: Value {
                value: Kind,
                metadata: String::from("type"),
            },
            length: Value {
                value: Size(1),
                metadata: String::from("size"),
            },
        },
        payload: Box::new([7]),
    };
    let original = value.payload.as_ptr();
    let error = value.try_into_type::<Other>().unwrap_err();
    assert_eq!(error.source, RejectionError::Changed);
    assert_eq!(
        core::error::Error::source(&error)
            .unwrap()
            .downcast_ref::<RejectionError>(),
        Some(&RejectionError::Changed)
    );
    let value = error.original;
    assert_eq!(value.header.r#type.metadata, "type");
    assert_eq!(value.header.length.metadata, "size");
    assert_eq!(value.payload.as_ptr(), original);
    assert_eq!(
        value
            .try_into_type::<Kind>()
            .unwrap()
            .without_metadata()
            .header,
        Tlv::<_, Size, _>::new(Kind, [7]).unwrap().header
    );

    // Non-Debug payloads still keep Debug and core::error::Error on ChangeTypeError.
    struct NonDebugPayload(u8);
    fn assert_error<E: core::error::Error>(_: &E) {}
    let non_debug = Tlv {
        header: TlvHeader {
            r#type: Value {
                value: Kind,
                metadata: (),
            },
            length: Value {
                value: Size(1),
                metadata: (),
            },
        },
        payload: NonDebugPayload(42),
    };
    let Err(err) = non_debug.try_into_type::<Other>() else {
        panic!("expected rejection");
    };
    assert_error(&err);
    assert!(format!("{err:?}").contains("Changed"));
    assert_eq!(err.source, RejectionError::Changed);
    assert_eq!(err.original.payload.0, 42);
}

#[test]
fn total_saturates_only_beyond_the_widest_count() {
    struct Wide(u128);
    impl KnownLen for Wide {
        type Length = u8;
        fn known_len(&self) -> u8 {
            16
        }
    }
    impl PayloadLen for Wide {
        type Length = u128;
        fn payload_len(&self) -> u128 {
            self.0
        }
    }
    let make = |n| Tlv {
        header: TlvHeader {
            r#type: Value {
                value: Kind,
                metadata: (),
            },
            length: Value {
                value: Wide(n),
                metadata: (),
            },
        },
        payload: (),
    };
    assert_eq!(make(u128::MAX - 18).known_len(), u128::MAX - 1);
    assert_eq!(make(u128::MAX - 17).known_len(), u128::MAX);
    assert_eq!(make(u128::MAX - 16).known_len(), u128::MAX);
}

#[test]
fn a_short_sink_distinguishes_the_two_header_fields() {
    let header = Tlv::<_, Size, _>::new(Kind, *b"a").unwrap().header;
    let mut buf = [0; 2];
    let mut empty = DirectAccess(&mut buf[..0]);
    assert!(
        matches!(ready(header.encode_into(&mut empty)), Err(WriteHeaderError::Type {source}) if source.completed()==0)
    );
    let mut short = DirectAccess(&mut buf[..]);
    assert!(
        matches!(ready(header.encode_into(&mut short)), Err(WriteHeaderError::Length {source}) if source.completed()==1)
    );
    assert_eq!(buf, [1, 0]);
}

#[test]
fn staged_raw_tag_can_be_reinterpreted_without_reading_again() {
    let bytes = &b"\x01\0\x02ab!"[..];
    let raw = ready(Tlv::<[u8; 1], Size, BoundedPayload<_, u16>>::decode_from(
        bytes,
    ))
    .unwrap();
    let typed = raw.try_into_type::<Kind>().unwrap();
    assert_eq!(typed.header.r#type.value, Kind);
    assert_eq!(ready(typed.payload.finish()).unwrap(), b"!");
}

fn send<T: Future + Send>(future: T) -> T::Output {
    ready(future)
}

#[call]
async fn staged_then_whole<A: ReceiverAccess<Family: Read<Metadata = (), Error = !>>>(
    io: &mut A,
) -> [u8; 2] {
    let mut first = Tlv::<Kind, Size, BoundedPayload<&mut A, u16>>::decode_from(&mut *io)
        .await
        .unwrap();
    let [a] = first.payload.decode_to_end::<[u8; 1], _>().await.unwrap();
    let io = first.payload.into_source().ok().unwrap();
    let second = Tlv::<Kind, Size, [u8; 1]>::decode_from(io).await.unwrap();
    [a, second.payload[0]]
}

#[call]
async fn send_envelope<A: ReceiverAccess<Family: Write<(), Report = (), Error = !>>>(io: &mut A) {
    Tlv::<_, Size, _>::new(Kind, *b"a")
        .unwrap()
        .encode_into(io)
        .await
        .unwrap();
}

#[test]
fn generic_calls_read_and_write_send_futures() {
    let mut source = &b"\x01\0\x01a\x01\0\x01b!"[..];
    assert_eq!(send(source.staged_then_whole_unpin()), *b"ab");
    assert_eq!(source, b"!");
    let mut sink = Vec::new();
    send(sink.send_envelope_unpin());
    assert_eq!(sink, b"\x01\0\x01a");
}

#[test]
fn measured_sources_encode_through_each_copy_path() {
    use core::num::NonZeroUsize;
    use nitori_codec::payload::{Buffered, Chunks, Fill};
    let bytes = &b"abc"[..];
    let chunk_maximum = NonZeroUsize::MIN;
    macro_rules! check {
        ($payload:expr) => {{
            let frame = ready(Tlv::<_, Size, _>::new_async(Kind, $payload)).unwrap();
            assert_eq!(frame.header.length.value, Size(3));
            let mut sink = DirectAccess(Vec::new());
            let output = ready(frame.encode_into(&mut sink)).unwrap();
            assert_eq!(output.payload.count, 3);
            assert_eq!(sink.0, b"\x01\0\x03abc");
        }};
    }
    check!(Chunks {
        source: DirectAccess(bytes),
        chunk_maximum
    });
    check!(Fill {
        source: DirectAccess(bytes),
        chunk_maximum
    });
    check!(Buffered {
        source: DirectAccess(bytes),
        buffer: [0u8; 2]
    });
}

#[test]
fn header_and_envelope_errors_implement_error_with_non_debug_metadata() {
    struct Opaque;

    #[derive(Debug)]
    struct Rejected;
    impl core::fmt::Display for Rejected {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.write_str("rejected")
        }
    }
    impl core::error::Error for Rejected {}

    fn assert_error<E: core::error::Error>(error: &E) -> String {
        format!("{error:?}")
    }

    let raw_header = TlvHeader {
        r#type: Value {
            value: [2u8],
            metadata: Opaque,
        },
        length: Value {
            value: Size(1),
            metadata: Opaque,
        },
    };
    let header_err: ReadHeaderError<!, !, Rejected, _> = ReadHeaderError::InvalidType {
        source: Rejected,
        header: raw_header,
    };
    let rendered = assert_error(&header_err);
    assert!(rendered.contains("InvalidType"));
    assert!(rendered.contains("Rejected"));
    assert!(core::error::Error::source(&header_err).is_some());

    let tlv_err: DecodeTlvError<_, !, u16> = DecodeTlvError::Header { source: header_err };
    let tlv_rendered = assert_error(&tlv_err);
    assert!(tlv_rendered.contains("Header"));
    assert!(core::error::Error::source(&tlv_err).is_some());
}

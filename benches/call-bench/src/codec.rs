//! The frame format as tokio-util codecs: the sans-IO way to read and write
//! frames. Decoding hands out a field section once all of it is buffered, and
//! DATA in whatever pieces are buffered, without copying.
use crate::{
    common::{Counters, Progress},
    fields::Fields,
    workload::{Frame, FrameHeader, Kind, Protocol, Work},
};
use bytes::{Buf, BytesMut};
use std::{io, marker::PhantomData};
use tokio_util::codec::{Decoder, Encoder, FramedRead};

/// The longest field section the decoder collects, in every scenario. An
/// HTTP/3 stream buffer holds no more; the other buffers it decodes from
/// could, but the sections of the corpus are far shorter.
pub const MAX_SECTION: usize = 64 * 1024;

pub enum Item {
    /// A whole field section.
    Headers(BytesMut),
    /// A piece of DATA payload.
    Data(BytesMut),
}

pub struct FrameDecoder<P> {
    /// The header of a HEADERS frame whose field section is incomplete.
    pending: Option<FrameHeader>,
    /// DATA payload still to come.
    remaining: usize,
    /// Items handed out so far.
    produced: u64,
    protocol: PhantomData<P>,
}
impl<P> Default for FrameDecoder<P> {
    fn default() -> Self {
        Self {
            pending: None,
            remaining: 0,
            produced: 0,
            protocol: PhantomData,
        }
    }
}
/// A `FramedRead` changes when it reads bytes or hands out an item.
impl<R, P> Progress for FramedRead<R, FrameDecoder<P>> {
    fn progress(&self) -> u64 {
        (self.decoder().produced << 32) + self.read_buffer().len() as u64
    }
}
impl<P: Protocol> Decoder for FrameDecoder<P> {
    type Item = Item;
    type Error = io::Error;
    fn decode(&mut self, source: &mut BytesMut) -> io::Result<Option<Item>> {
        let item = self.decode_next(source)?;
        self.produced += item.is_some() as u64;
        Ok(item)
    }
    fn decode_eof(&mut self, source: &mut BytesMut) -> io::Result<Option<Item>> {
        let item = self.decode(source)?;
        if item.is_none() && !(source.is_empty() && self.is_between_frames()) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(item)
    }
}
impl<P: Protocol> FrameDecoder<P> {
    /// Whether no frame has begun that is still incomplete, apart from what
    /// is in the buffer. The frame's header may have left the buffer already.
    pub fn is_between_frames(&self) -> bool {
        self.pending.is_none() && self.remaining == 0
    }
    /// Decode every item that is ready.
    pub fn decode_ready(&mut self, source: &mut BytesMut, items: &mut Vec<Item>) {
        while let Some(item) = self.decode(source).unwrap() {
            items.push(item);
        }
    }
    fn decode_next(&mut self, source: &mut BytesMut) -> io::Result<Option<Item>> {
        if self.remaining == 0 && self.pending.is_none() {
            let mut length = 0;
            loop {
                let needed = P::header_needed(&source[..length]);
                if needed == 0 {
                    break;
                }
                if length + needed > source.len() {
                    return Ok(None);
                }
                length += needed;
            }
            let header = P::parse_header(&source[..length])?;
            source.advance(length);
            match header.kind {
                Kind::Headers if header.length > MAX_SECTION => {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                Kind::Headers => self.pending = Some(header),
                Kind::Data if header.length == 0 => return Ok(Some(Item::Data(BytesMut::new()))),
                Kind::Data => self.remaining = header.length,
            }
        }
        if let Some(header) = self.pending {
            if source.len() < header.length {
                source.reserve(header.length - source.len());
                return Ok(None);
            }
            self.pending = None;
            return Ok(Some(Item::Headers(source.split_to(header.length))));
        }
        if source.is_empty() {
            return Ok(None);
        }
        let count = self.remaining.min(source.len());
        self.remaining -= count;
        Ok(Some(Item::Data(source.split_to(count))))
    }
}

/// Process a decoded item: decode a field section, or visit DATA.
pub fn process<P: Protocol>(item: Item, fields: &mut Fields, work: Work) -> u64 {
    match item {
        Item::Headers(block) => {
            P::decode_fields(&block, fields).expect("a valid field section");
            fields.checksum()
        }
        Item::Data(payload) => work.read(&payload),
    }
}

/// Process items while keeping track of the codec's buffer.
pub struct Processor<P> {
    pub fields: Fields,
    pub checksum: u64,
    work: Work,
    protocol: PhantomData<P>,
}
impl<P: Protocol> Processor<P> {
    pub fn new(work: Work) -> Self {
        Self {
            fields: Fields::default(),
            checksum: 0,
            work,
            protocol: PhantomData,
        }
    }
    pub fn add(&mut self, item: Item) {
        self.checksum += process::<P>(item, &mut self.fields, self.work);
    }
    pub fn note_buffer(&self, counters: &Counters, buffer: &BytesMut) {
        counters.buffer_at_least(buffer.capacity());
    }
}

/// Encodes frames, field sections included, into the codec's buffer.
pub struct FrameEncoder<P> {
    fields: Vec<u8>,
    protocol: PhantomData<P>,
}
impl<P> Default for FrameEncoder<P> {
    fn default() -> Self {
        Self {
            fields: Vec::new(),
            protocol: PhantomData,
        }
    }
}
impl<P: Protocol> Encoder<Frame<'_>> for FrameEncoder<P> {
    type Error = io::Error;
    fn encode(&mut self, frame: Frame<'_>, output: &mut BytesMut) -> io::Result<()> {
        frame.encode::<P>(&mut self.fields, output);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workload::Http3;

    #[test]
    fn a_field_section_too_long_to_collect_is_refused_at_its_header() {
        for (length, accepted) in [(MAX_SECTION, true), (MAX_SECTION + 1, false)] {
            let mut decoder = FrameDecoder::<Http3>::default();
            let mut source = BytesMut::new();
            let kind = Kind::Headers;
            Http3::write_header(FrameHeader { kind, length }, 0, false, &mut source);
            match decoder.decode(&mut source) {
                Ok(item) => assert!(accepted && item.is_none(), "{length}"),
                Err(error) => {
                    assert!(!accepted, "{length}");
                    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
                }
            }
        }
    }

    #[test]
    fn a_frame_cut_off_at_the_end_is_an_error() {
        // A DATA frame of one byte and one of two, a HEADERS frame of two,
        // and a type without a length.
        for cut in [&[0, 1][..], &[0, 2, 7], &[1, 2, 0], &[0]] {
            let mut decoder = FrameDecoder::<Http3>::default();
            let mut source = BytesMut::from(cut);
            let error = loop {
                match decoder.decode_eof(&mut source) {
                    Ok(Some(_)) => {}
                    Ok(None) => panic!("{cut:?} is not whole"),
                    Err(error) => break error,
                }
            };
            assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof, "{cut:?}");
        }
        let mut decoder = FrameDecoder::<Http3>::default();
        let mut whole = BytesMut::from(&[0, 1, 7][..]);
        assert!(decoder.decode_eof(&mut whole).unwrap().is_some());
        assert!(decoder.decode_eof(&mut whole).unwrap().is_none());
    }
}

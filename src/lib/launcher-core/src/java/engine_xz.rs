//! A single-stream `.xz` decoder (the container walk over `lzma-rust`).
//!
//! The launcher's Android JRE bundles (see `engine.rs`) are `.tar.xz`
//! archives produced by standard `xz` tooling. This module peels the
//! container — stream header, block headers, index, footer — and presents
//! the concatenated uncompressed data as one [`std::io::Read`] which the
//! ustar extractor in `javamanager` consumes directly, so a bundle
//! unpacks without ever holding more than a block of the archive in
//! memory.
//!
//! What is implemented, and what is deliberately not:
//!
//! - **Blocks**: every block-header shape the reference encoder emits —
//!   with or without the optional compressed / uncompressed size fields,
//!   any filter count of which one must be LZMA2 (the only filter the
//!   JRE bundles use; delta / BCJ filters are rejected with a clear
//!   error). Boundaries come from the optional compressed size when the
//!   header carries it, and otherwise from the LZMA2 end marker plus the
//!   counted stream position — the decoder in `lzma-rust` reads its
//!   source strictly byte-exact, so the walk stays precise.
//! - **Index + footer**: parsed (indicator, record count, per-record
//!   varints, padding, CRC32, 12-byte footer) so the reader lands exactly
//!   on what follows — a concatenated stream's magic, or a clean end.
//! - **Not verified here**: the container's internal CRCs. The bundle
//!   catalog pins the SHA-256 of each whole file before anything is
//!   unpacked, which is a strictly stronger guarantee; re-verifying the
//!   CRCs would double the decode cost for no new safety.

use std::io::{Error, ErrorKind, Read, Result, Take};

/// The `.xz` stream magic: `0xFD "7zXZ\0"`.
const STREAM_MAGIC: [u8; 6] = [0xFD, b'7', b'z', b'X', b'Z', 0x00];

/// Check-type nibble → bytes of check data after each block.
const CHECK_SIZES: [u8; 16] = [
    0, 4, 4, 4, 8, 8, 8, 8, 16, 16, 32, 32, 32, 32, 32, 32,
];

/// LZMA2 filter id (`0x21`) — the only filter this decoder accepts.
const FILTER_LZMA2: u64 = 0x21;

/// One `.xz` file presented as a continuous [`Read`] of the uncompressed
/// bytes of all its blocks (and, for concatenated files, of all its
/// streams).
///
/// Blocks are decoded lazily, one armed at a time; the source reader
/// moves between this struct and the active block decoder through
/// `LZMA2Reader::into_inner`, so no copy or buffering of the compressed
/// data is needed.
pub struct XzReader<R: Read> {
    /// The source, shared with the block decoder. `None` while a block
    /// decoder owns it; recovered (with its consumed-count) when the
    /// block ends.
    source: Option<CountingReader<R>>,
    /// The block being decoded; `None` between blocks.
    block: Option<lzma_rust::LZMA2Reader<Take<CountingReader<R>>>>,
    /// Check bytes that follow every block, from the stream flags.
    check_size: usize,
    /// `true` once the last stream's footer has been crossed and the
    /// source is exhausted.
    done: bool,
}

/// A reader that counts the bytes passing through it.
struct CountingReader<R: Read> {
    inner: R,
    count: u64,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let n = self.inner.read(buf)?;
        self.count += n as u64;
        Ok(n)
    }
}

/// One parsed block header.
struct BlockHeader {
    /// Compressed data length, when the header carries it.
    compressed_size: Option<u64>,
    /// The LZMA2 dictionary size.
    dict_size: u32,
}

/// Read one xz multibyte integer (little-endian, 7 bits per byte, the
/// high bit set means more bytes follow). Returns the value and how many
/// bytes it occupied (the index padding needs the encoded length).
fn read_varint<R: Read>(reader: &mut R) -> Result<(u64, usize)> {
    let mut value: u64 = 0;
    let mut len = 0usize;
    let mut shift = 0u32;
    loop {
        let mut byte = [0u8; 1];
        reader.read_exact(&mut byte)?;
        len += 1;
        value |= u64::from(byte[0] & 0x7F) << shift;
        if byte[0] & 0x80 == 0 {
            return Ok((value, len));
        }
        shift += 7;
        if shift >= 64 {
            return Err(Error::new(ErrorKind::InvalidData, "xz varint too long"));
        }
    }
}

/// The same varint, parsed from a byte slice at `offset`; returns the
/// value and its encoded length. Block headers parse from a buffer, so
/// no reader is involved.
fn read_varint_slice(buf: &[u8], offset: usize) -> Result<(u64, usize)> {
    let mut value: u64 = 0;
    let mut shift = 0u32;
    let mut pos = offset;
    loop {
        if pos >= buf.len() {
            return Err(Error::new(ErrorKind::InvalidData, "truncated xz varint"));
        }
        let byte = buf[pos];
        pos += 1;
        value |= u64::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Ok((value, pos - offset));
        }
        shift += 7;
        if shift >= 64 {
            return Err(Error::new(ErrorKind::InvalidData, "xz varint too long"));
        }
    }
}

/// LZMA2 dictionary size from the filter's one-byte property.
fn lzma2_dict_size(props: u8) -> u64 {
    if props == 40 {
        u64::from(u32::MAX)
    } else {
        u64::from(2 | (props & 1)) << (u32::from(props) / 2 + 11)
    }
}

impl<R: Read> XzReader<R> {
    /// Start reading the `.xz` stream in `source`.
    ///
    /// The stream header (magic + flags + CRC32) is validated; the flags
    /// only tell us the per-block check size. The CRC itself is skipped —
    /// the catalog's whole-file SHA-256 pins the content.
    pub fn new(mut source: R) -> Result<Self> {
        let mut magic = [0u8; 6];
        source.read_exact(&mut magic)?;
        if magic != STREAM_MAGIC {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "not an xz stream (bad magic)",
            ));
        }
        let mut flags = [0u8; 2];
        source.read_exact(&mut flags)?;
        if flags[0] != 0 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "unsupported xz stream flags (must be zero)",
            ));
        }
        let mut header_crc = [0u8; 4];
        source.read_exact(&mut header_crc)?;
        Ok(Self {
            source: Some(CountingReader { inner: source, count: 0 }),
            block: None,
            check_size: CHECK_SIZES[(flags[1] & 0x0F) as usize] as usize,
            done: false,
        })
    }

    /// Read the stream header of a stream the source just entered
    /// (everything after its magic), updating the check size.
    fn enter_stream(&mut self) -> Result<()> {
        let source = self
            .source
            .as_mut()
            .ok_or_else(|| Error::new(ErrorKind::Other, "xz reader state error"))?;
        let mut flags = [0u8; 2];
        source.inner.read_exact(&mut flags)?;
        if flags[0] != 0 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "unsupported xz stream flags (must be zero)",
            ));
        }
        let mut header_crc = [0u8; 4];
        source.inner.read_exact(&mut header_crc)?;
        self.check_size = CHECK_SIZES[(flags[1] & 0x0F) as usize] as usize;
        Ok(())
    }

    /// Peek the source's next byte and arm the next block — or, when the
    /// index indicator follows, walk the index + footer and arm the next
    /// stream's first block. Sets `done` at a clean end of file.
    fn arm_next(&mut self) -> Result<()> {
        while !self.done && self.block.is_none() {
            let source = self
                .source
                .as_mut()
                .ok_or_else(|| Error::new(ErrorKind::Other, "xz reader state error"))?;
            let mut first = [0u8; 1];
            source.inner.read_exact(&mut first)?;
            if first[0] == 0x00 {
                self.skip_index_and_footer()?;
            } else {
                self.parse_and_arm_block(first[0])?;
            }
        }
        Ok(())
    }

    /// Parse the block header (its size byte already read) and arm the
    /// LZMA2 decoder.
    fn parse_and_arm_block(&mut self, size_byte: u8) -> Result<()> {
        let mut source = self
            .source
            .take()
            .ok_or_else(|| Error::new(ErrorKind::Other, "xz reader state error"))?;
        let header_size = (size_byte as usize + 1) * 4;
        let mut head = vec![0u8; header_size - 1];
        source.inner.read_exact(&mut head)?;

        let flags = head[0];
        let num_filters = (flags & 0x03) as usize + 1;
        let has_compressed = flags & 0x40 != 0;
        let has_uncompressed = flags & 0x80 != 0;

        // Walk the optional sizes + the filters inside the header (the
        // last four bytes are padding + CRC32, never parsed here).
        let mut pos = 1usize;
        let mut compressed_size = None;
        if has_compressed {
            let (value, len) = read_varint_slice(&head[pos..], 0)?;
            compressed_size = Some(value);
            pos += len;
        }
        if has_uncompressed {
            let (_, len) = read_varint_slice(&head[pos..], 0)?;
            pos += len;
        }
        let mut dict_size = 8u64 << 20; // reference default when absent
        for _ in 0..num_filters {
            let (filter_id, len) = read_varint_slice(&head[pos..], 0)?;
            pos += len;
            let (props_size, len) = read_varint_slice(&head[pos..], 0)?;
            pos += len;
            let props_size = props_size as usize;
            if pos + props_size > head.len() - 4 {
                return Err(Error::new(
                    ErrorKind::InvalidData,
                    "truncated xz filter properties",
                ));
            }
            if filter_id == FILTER_LZMA2 {
                if props_size != 1 {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        "LZMA2 filter needs exactly one property byte",
                    ));
                }
                dict_size = lzma2_dict_size(head[pos]);
            } else {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    format!("unsupported xz filter 0x{filter_id:x}"),
                ));
            }
            pos += props_size;
        }

        let header = BlockHeader {
            compressed_size,
            dict_size: dict_size.min(u64::from(u32::MAX)) as u32,
        };

        // Arm the decoder over the source, bounded by the header's
        // compressed size when it carries one; without it the end marker
        // ends the block and the counted position drives the padding.
        source.count = 0; // count this block's data bytes only
        let limit = header.compressed_size.unwrap_or(u64::MAX);
        self.block = Some(lzma_rust::LZMA2Reader::new(
            source.take(limit),
            header.dict_size,
            None,
        ));
        Ok(())
    }

    /// The block decoder finished (end marker or size limit): recover
    /// the source, skip the block padding + check bytes, and arm
    /// whatever follows.
    fn finish_block(&mut self) -> Result<()> {
        let decoder = self
            .block
            .take()
            .expect("a block is armed while finishing one");
        let taken = decoder.into_inner();
        let counting = taken.into_inner();
        let consumed = counting.count;
        self.source = Some(counting);

        let skip = (4 - (consumed % 4)) % 4 + self.check_size as u64;
        if skip > 0 {
            let source = self
                .source
                .as_mut()
                .ok_or_else(|| Error::new(ErrorKind::Other, "xz reader state error"))?;
            let mut pad = vec![0u8; skip as usize];
            source.inner.read_exact(&mut pad)?;
        }
        Ok(())
    }

    /// The index indicator (0x00) has been read: parse the index and
    /// the stream footer, then continue into a following concatenated
    /// stream or mark the reader done at a clean end of file.
    fn skip_index_and_footer(&mut self) -> Result<()> {
        // Index: record count, then per record two varints (unpadded
        // size, uncompressed size — their values are not needed, only
        // their encoded lengths for the padding).
        let source = self
            .source
            .as_mut()
            .ok_or_else(|| Error::new(ErrorKind::Other, "xz reader state error"))?;
        let (record_count, first_len) = read_varint(&mut source.inner)?;
        let mut index_len = 1 + first_len;
        for _ in 0..record_count {
            for _ in 0..2 {
                let (_, len) = read_varint(&mut source.inner)?;
                index_len += len;
            }
        }
        let padding = (4 - (index_len % 4)) % 4;
        if padding > 0 {
            let mut pad = vec![0u8; padding as usize];
            source.inner.read_exact(&mut pad)?;
        }
        let mut index_crc = [0u8; 4];
        source.inner.read_exact(&mut index_crc)?;

        // Footer: CRC32 (4) + backward size (4) + stream flags (2) +
        // the trailing magic "YZ" (2).
        let mut footer = [0u8; 12];
        source.inner.read_exact(&mut footer)?;
        if &footer[10..12] != b"YZ" {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "bad xz stream footer",
            ));
        }

        // Whatever follows the footer is either another stream's magic
        // or the end of the file.
        let mut next = [0u8; 1];
        match source.inner.read(&mut next) {
            Ok(0) => {
                self.done = true;
                Ok(())
            }
            Ok(_) => {
                let mut magic = vec![next[0]];
                let mut rest = [0u8; 5];
                source.inner.read_exact(&mut rest)?;
                magic.extend_from_slice(&rest);
                if magic != STREAM_MAGIC {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        "trailing bytes after the xz stream",
                    ));
                }
                self.enter_stream()
            }
            Err(e) => Err(e),
        }
    }
}

impl<R: Read> Read for XzReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.done && self.block.is_none() {
                return Ok(0);
            }
            if self.block.is_none() {
                self.arm_next()?;
                if self.done && self.block.is_none() {
                    return Ok(0);
                }
            }
            let decoder = self
                .block
                .as_mut()
                .expect("a block is armed after arm_next");
            match decoder.read(buf) {
                Ok(0) => {
                    // Block finished — cross the boundary and retry.
                    self.finish_block()?;
                }
                Ok(n) => return Ok(n),
                Err(e) => return Err(e),
            }
        }
    }
}

/// Decode an entire `.xz` stream (or concatenated streams) to a vector —
/// tests and small blobs only; the JRE bundles stream through
/// [`XzReader`] straight into the tar extractor instead.
pub fn decode_to_vec<R: Read>(source: R) -> Result<Vec<u8>> {
    let mut reader = XzReader::new(source)?;
    let mut out = Vec::new();
    reader.read_to_end(&mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny `jre8`-shaped tar.xz produced by Python's `lzma` (single
    /// block, **no** size fields, CRC32 check) — the harder header
    /// shape, exercising the end-marker boundary walk.
    const SMALL_XZ: [u8; 252] = [
        0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00, 0x00, 0x01, 0x69, 0x22, 0xde, 0x36, 0x02, 0x00, 0x21, 0x01,
        0x16, 0x00, 0x00, 0x00, 0x74, 0x2f, 0xe5, 0xa3, 0xe0, 0x27, 0xff, 0x00, 0xbe, 0x5d, 0x00, 0x35,
        0x1c, 0x88, 0xca, 0xa8, 0xe0, 0x61, 0xe2, 0xbd, 0x7f, 0xcc, 0xe7, 0xb7, 0x33, 0xb8, 0x40, 0x0f,
        0x58, 0x3e, 0xc5, 0x6a, 0xae, 0x31, 0xd0, 0xba, 0x57, 0x37, 0xfe, 0xb4, 0x2a, 0xcd, 0xa8, 0x17,
        0x73, 0xf1, 0x40, 0xf7, 0x4b, 0xcc, 0xde, 0x87, 0xa5, 0x26, 0x58, 0x99, 0x5f, 0xff, 0x59, 0xf6,
        0x64, 0xeb, 0xd3, 0x61, 0x46, 0x69, 0xa2, 0xa4, 0x1c, 0xc0, 0x9e, 0x4b, 0x66, 0xbd, 0x68, 0x88,
        0x54, 0x31, 0x9a, 0x2f, 0xb5, 0xa6, 0x5e, 0x4b, 0x4b, 0xec, 0xe9, 0xa4, 0x45, 0x17, 0x33, 0x2d,
        0x9b, 0xb0, 0x52, 0x9f, 0xf4, 0x01, 0x36, 0x65, 0x96, 0x8a, 0xc3, 0xfa, 0x84, 0x3f, 0x33, 0x05,
        0xd1, 0x71, 0x76, 0x25, 0xd4, 0x66, 0xc5, 0x02, 0x3c, 0x73, 0xce, 0xf5, 0xe2, 0x39, 0x91, 0xe1,
        0x6b, 0x6c, 0xe8, 0x67, 0xec, 0x19, 0x9d, 0xd5, 0x22, 0xd3, 0x07, 0x56, 0x0d, 0x3b, 0x4a, 0x40,
        0xc0, 0xab, 0xf6, 0x8e, 0xe8, 0x7d, 0xf5, 0xd2, 0xb5, 0x78, 0xf6, 0x2b, 0x52, 0x43, 0xe0, 0x4a,
        0x2d, 0xc1, 0xee, 0x29, 0x6c, 0xcc, 0x23, 0xf1, 0xd5, 0xff, 0xf5, 0x65, 0x1d, 0xfc, 0xe1, 0x93,
        0x4e, 0x02, 0x34, 0xe9, 0x6c, 0x72, 0x5b, 0x49, 0xb7, 0x14, 0xab, 0x4c, 0x12, 0xb5, 0xd2, 0xd3,
        0x3c, 0xad, 0x5b, 0x0b, 0x75, 0xd4, 0x46, 0xb2, 0xe9, 0x6e, 0x2e, 0x60, 0x00, 0x00, 0x00, 0x00,
        0xc7, 0xca, 0x27, 0x24, 0x00, 0x01, 0xd6, 0x01, 0x80, 0x50, 0x00, 0x00, 0xd4, 0x9a, 0xb7, 0xbb,
        0x3e, 0x30, 0x0d, 0x8b, 0x02, 0x00, 0x00, 0x00, 0x00, 0x01, 0x59, 0x5a,
    ];

    /// Two concatenated single-block streams (the `cat a.xz b.xz` shape)
    /// — 12 text files across the two streams.
    const TWO_STREAMS_XZ: [u8; 396] = [
        0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00, 0x00, 0x01, 0x69, 0x22, 0xde, 0x36, 0x02, 0x00, 0x21, 0x01,
        0x16, 0x00, 0x00, 0x00, 0x74, 0x2f, 0xe5, 0xa3, 0xe0, 0x27, 0xff, 0x00, 0x9c, 0x5d, 0x00, 0x32,
        0x1a, 0x4a, 0xa7, 0x25, 0x79, 0x91, 0x12, 0x8e, 0x84, 0xa1, 0xe3, 0xa1, 0xb8, 0x7c, 0x11, 0xc7,
        0x73, 0xc6, 0x9d, 0xa9, 0x7c, 0xff, 0x30, 0x81, 0x65, 0xb4, 0x2f, 0x72, 0xc1, 0x60, 0x44, 0xe0,
        0x5d, 0x21, 0x33, 0x4b, 0x61, 0x94, 0x5f, 0x62, 0xd9, 0xd8, 0xc5, 0x17, 0x3c, 0x30, 0xea, 0x78,
        0x57, 0x03, 0xd5, 0x53, 0x29, 0x54, 0xef, 0x6d, 0xfb, 0x5a, 0xb0, 0xf8, 0x5a, 0xd3, 0xa4, 0xdf,
        0xd2, 0xde, 0xfc, 0xcd, 0xe6, 0x55, 0xa6, 0xc3, 0xbb, 0xba, 0xff, 0xe3, 0x27, 0x86, 0xd4, 0x0b,
        0xd3, 0x63, 0xc8, 0x26, 0x85, 0xc8, 0xc3, 0xc3, 0x6a, 0x04, 0x3f, 0xe8, 0x81, 0xfb, 0x56, 0xa8,
        0x40, 0xf0, 0x26, 0x11, 0xe3, 0x67, 0x3d, 0x24, 0x3f, 0xfe, 0xb8, 0xfd, 0x23, 0xe5, 0xb2, 0xf8,
        0x52, 0x70, 0xde, 0xca, 0xbd, 0x6b, 0xe1, 0xd8, 0x43, 0xa9, 0x55, 0xab, 0xaf, 0x0b, 0xb0, 0x48,
        0x8b, 0xd9, 0x94, 0x66, 0xc9, 0x1e, 0xb3, 0x1e, 0x85, 0x8d, 0x98, 0xe0, 0xc2, 0xbd, 0x7d, 0xcc,
        0x5f, 0x8b, 0x18, 0xb6, 0x33, 0x58, 0xb5, 0x62, 0xab, 0xa3, 0x00, 0x00, 0x56, 0x79, 0x02, 0x0d,
        0x00, 0x01, 0xb4, 0x01, 0x80, 0x50, 0x00, 0x00, 0x85, 0x34, 0x8b, 0xfe, 0x3e, 0x30, 0x0d, 0x8b,
        0x02, 0x00, 0x00, 0x00, 0x00, 0x01, 0x59, 0x5a, 0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00, 0x00, 0x01,
        0x69, 0x22, 0xde, 0x36, 0x02, 0x00, 0x21, 0x01, 0x16, 0x00, 0x00, 0x00, 0x74, 0x2f, 0xe5, 0xa3,
        0xe0, 0x27, 0xff, 0x00, 0x75, 0x5d, 0x00, 0x32, 0x1a, 0x4a, 0xa7, 0x25, 0x79, 0x91, 0x12, 0x8e,
        0x85, 0x27, 0x2a, 0x4e, 0x41, 0x72, 0x91, 0xc5, 0x7f, 0x41, 0x55, 0xea, 0xd3, 0xba, 0xad, 0xdc,
        0x63, 0xe9, 0xf7, 0x12, 0x49, 0xcc, 0x2d, 0x3a, 0x33, 0x47, 0xf9, 0xab, 0xfc, 0xfa, 0x2f, 0x5e,
        0xd7, 0x53, 0xbd, 0x3b, 0x24, 0x27, 0x6d, 0x20, 0x84, 0x1c, 0xe7, 0xb7, 0x4f, 0x72, 0x25, 0x30,
        0x7a, 0x94, 0xe1, 0xc7, 0xbb, 0x4e, 0x23, 0x0f, 0x4a, 0x49, 0xdc, 0x6d, 0xf2, 0x10, 0x23, 0xa3,
        0xb8, 0xa0, 0xa7, 0x59, 0xfc, 0x12, 0x1f, 0x7f, 0xa2, 0x9b, 0x06, 0x4f, 0x71, 0x2d, 0x75, 0xf1,
        0x47, 0x43, 0x3c, 0x5d, 0xb3, 0xfe, 0x0f, 0xfd, 0xbf, 0x74, 0x57, 0x06, 0xa4, 0xaf, 0xf6, 0xdf,
        0x6a, 0x85, 0x92, 0xe6, 0xd2, 0x80, 0x3a, 0x49, 0x35, 0x63, 0x63, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x3a, 0x0c, 0xef, 0x62, 0x00, 0x01, 0x8d, 0x01, 0x80, 0x50, 0x00, 0x00, 0xe0, 0x62, 0xfe, 0xdd,
        0x3e, 0x30, 0x0d, 0x8b, 0x02, 0x00, 0x00, 0x00, 0x00, 0x01, 0x59, 0x5a,
    ];

    /// The `SMALL_XZ` tar's payload: a fake `jre8` tree.
    #[test]
    fn decodes_the_no_sizes_block_shape() {
        let tar = decode_to_vec(&SMALL_XZ[..]).expect("decodes");
        assert_eq!(tar.len(), 10_240, "512 per header × 3 files + 2 end blocks");

        // Extract through the real tar reader and verify the tree.
        let dir = std::env::temp_dir().join(format!("folamc-xz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut reader = XzReader::new(&SMALL_XZ[..]).unwrap();
        crate::java::javamanager::extract_tar_stream(&mut reader, &dir).unwrap();

        let jvm = std::fs::read(dir.join("jre8/lib/server/libjvm.so")).unwrap();
        assert_eq!(jvm, b"fake jvm binary\x00v8");
        let java = std::fs::read(dir.join("jre8/bin/java")).unwrap();
        assert_eq!(java, b"#!/bin/sh");
        let release = std::fs::read(dir.join("jre8/RELEASE")).unwrap();
        assert_eq!(release, b"1.8.0_482");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Two concatenated streams decode as one continuous tar.
    #[test]
    fn decodes_concatenated_streams() {
        let dir = std::env::temp_dir().join(format!("folamc-xz2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut reader = XzReader::new(&TWO_STREAMS_XZ[..]).unwrap();
        crate::java::javamanager::extract_tar_stream(&mut reader, &dir).unwrap();

        for i in 0..12 {
            let path = dir.join(format!("dir/file{i:02}.txt"));
            let want = format!("file{i:02}-{}\n", "x".repeat(400));
            let got = std::fs::read_to_string(&path)
                .unwrap_or_else(|_| panic!("{} must exist", path.display()));
            assert_eq!(got, want, "file {i} content across the stream boundary");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Garbage refuses politely instead of panicking.
    #[test]
    fn rejects_non_xz_input() {
        let err = decode_to_vec(&b"not an xz file"[..]).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }

    /// Varint lengths drive the index padding.
    #[test]
    fn varint_lengths() {
        assert_eq!(read_varint_slice(&[0x00], 0).unwrap(), (0, 1));
        assert_eq!(read_varint_slice(&[0x7F], 0).unwrap(), (127, 1));
        assert_eq!(read_varint_slice(&[0x80, 0x01], 0).unwrap(), (128, 2));
        // 12 << 21 = 0x1800000 — the varint width the real bundles'
        // sizes use (and the jre-8 universal's uncompressed size exactly).
        assert_eq!(
            read_varint_slice(&[0x80, 0x80, 0x80, 0x0C], 0).unwrap(),
            (12 << 21, 4)
        );
    }

    /// The real thing: the actual `jre-8` `universal.tar.xz` from the
    /// runtime catalog (two LZMA2 blocks, **both** size fields present,
    /// CRC64 checks, sizes ≥ 2^21). Fetched from the pinned catalog URL
    /// when the network is reachable; skipped silently otherwise (CI
    /// runs offline).
    #[test]
    fn decodes_the_real_runtime_bundle() {
        let url = concat!(
            "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/",
            "8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f",
            "/ZalithLauncher/src/main/assets/runtimes/jre-8/universal.tar.xz",
        );
        // The crate's reqwest stack is async; drive it through a
        // current-thread runtime like the rest of launcher-core does.
        let fetched = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()
            .and_then(|rt| {
                rt.block_on(async move {
                    let client = reqwest::Client::builder().build().ok()?;
                    client
                        .get(url)
                        .send()
                        .await
                        .ok()?
                        .error_for_status()
                        .ok()?
                        .bytes()
                        .await
                        .ok()
                })
            });
        let Some(bundle) = fetched else {
            return; // offline: skip
        };
        if bundle.len() < 100 {
            return; // some proxy answered nonsense: skip
        }
        let decoded = decode_to_vec(&bundle[..]).expect("decode the real bundle");
        assert_eq!(decoded.len(), 29_327_360, "the pinned bundle's tar size");
        // The tar's SHA-256, computed over python-lzma's decoding of the
        // same file — an independent decoder cross-check.
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(&decoded);
        assert_eq!(
            hex(&digest),
            "1f2e2e31b0f5950034357a65af32ffb464f3159aef0775ce05ddefe4ae977acf"
        );
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}

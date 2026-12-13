// SPDX-License-Identifier: GPL-3.0-or-later
//! Splitting a GDSII stream into records and decoding their data.

use crate::LayoutError;

/// Record types, named as in the format's specification.
pub(super) mod rec {
    pub const HEADER: u8 = 0x00;
    pub const LIBNAME: u8 = 0x02;
    pub const UNITS: u8 = 0x03;
    pub const ENDLIB: u8 = 0x04;
    pub const BGNSTR: u8 = 0x05;
    pub const STRNAME: u8 = 0x06;
    pub const ENDSTR: u8 = 0x07;
    pub const BOUNDARY: u8 = 0x08;
    pub const PATH: u8 = 0x09;
    pub const SREF: u8 = 0x0A;
    pub const AREF: u8 = 0x0B;
    pub const TEXT: u8 = 0x0C;
    pub const LAYER: u8 = 0x0D;
    pub const DATATYPE: u8 = 0x0E;
    pub const WIDTH: u8 = 0x0F;
    pub const XY: u8 = 0x10;
    pub const ENDEL: u8 = 0x11;
    pub const SNAME: u8 = 0x12;
    pub const COLROW: u8 = 0x13;
    pub const NODE: u8 = 0x15;
    pub const TEXTTYPE: u8 = 0x16;
    pub const STRING: u8 = 0x19;
    pub const STRANS: u8 = 0x1A;
    pub const MAG: u8 = 0x1B;
    pub const ANGLE: u8 = 0x1C;
    pub const PATHTYPE: u8 = 0x21;
    pub const NODETYPE: u8 = 0x2A;
    pub const BOX: u8 = 0x2D;
    pub const BOXTYPE: u8 = 0x2E;
    pub const BGNEXTN: u8 = 0x30;
    pub const ENDEXTN: u8 = 0x31;
}

/// One record: its type, its data and where it started.
///
/// `'a` ties the data to the input: a record borrows the file's bytes and copies nothing.
#[derive(Debug, Clone, Copy)]
pub(super) struct Record<'a> {
    pub kind: u8,
    pub data: &'a [u8],
    pub offset: usize,
}

impl Record<'_> {
    pub fn error(&self, message: impl Into<String>) -> LayoutError {
        LayoutError::Malformed {
            format: "GDSII",
            offset: self.offset,
            message: message.into(),
        }
    }

    /// The `i`-th 2-byte signed number.
    pub fn int16(&self, i: usize) -> Result<i16, LayoutError> {
        self.data
            .get(i * 2..i * 2 + 2)
            .and_then(|b| b.try_into().ok())
            .map(i16::from_be_bytes)
            .ok_or_else(|| self.error("record is too short for a 2-byte number"))
    }

    /// The `i`-th 2-byte number, read as unsigned.
    pub fn uint16(&self, i: usize) -> Result<u16, LayoutError> {
        self.int16(i).map(|v| u16::from_be_bytes(v.to_be_bytes()))
    }

    /// The `i`-th 4-byte signed number.
    pub fn int32(&self, i: usize) -> Result<i32, LayoutError> {
        self.data
            .get(i * 4..i * 4 + 4)
            .and_then(|b| b.try_into().ok())
            .map(i32::from_be_bytes)
            .ok_or_else(|| self.error("record is too short for a 4-byte number"))
    }

    /// The `i`-th 8-byte real. This predates IEEE floating point: one sign bit, a 7-bit power of
    /// 16 offset by 64, and a 56-bit fraction.
    pub fn real(&self, i: usize) -> Result<f64, LayoutError> {
        let raw = self
            .data
            .get(i * 8..i * 8 + 8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_be_bytes)
            .ok_or_else(|| self.error("record is too short for an 8-byte number"))?;
        let exponent = i32::try_from((raw >> 56) & 0x7f).unwrap_or(0) - 64;
        #[allow(clippy::cast_precision_loss)] // 56 bits rounded to 53 is what every reader does
        let fraction = (raw & 0x00ff_ffff_ffff_ffff) as f64 / 72_057_594_037_927_936.0; // 2^56
        let value = fraction * 16f64.powi(exponent);
        Ok(if raw >> 63 == 1 { -value } else { value })
    }

    /// Text, without the zero byte that pads it to an even length.
    pub fn text(&self) -> String {
        let end = self.data.iter().position(|b| *b == 0);
        String::from_utf8_lossy(
            self.data
                .get(..end.unwrap_or(self.data.len()))
                .unwrap_or(&[]),
        )
        .into_owned()
    }
}

/// Walks the stream record by record.
pub(super) struct Records<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Records<'a> {
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    /// The next record; `until` names the record the caller still waits for.
    pub fn expect_next(&mut self, until: &str) -> Result<Record<'a>, LayoutError> {
        let offset = self.at;
        let fail = |message: String| LayoutError::Malformed {
            format: "GDSII",
            offset,
            message,
        };
        let header = self
            .bytes
            .get(offset..offset + 4)
            .ok_or_else(|| fail(format!("file ends before {until}")))?;
        let &[hi, lo, kind, _data_type] = header else {
            return Err(fail(format!("file ends before {until}")));
        };
        let len = usize::from(u16::from_be_bytes([hi, lo]));
        if len < 4 {
            return Err(fail(format!(
                "record length {len} is shorter than its header"
            )));
        }
        let data = self
            .bytes
            .get(offset + 4..offset + len)
            .ok_or_else(|| fail("file ends inside a record".to_owned()))?;
        self.at = offset + len;
        Ok(Record { kind, data, offset })
    }
}

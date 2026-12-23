// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2022 yuzu Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Rust adaptation of src/common/uuid/uuid.{ixx,cpp} and common:tiny_mt.

use std::fmt;
use std::io;
use std::str::FromStr;

const BYTE_COUNT: usize = 16;
const RAW_HEX_LENGTH: usize = BYTE_COUNT * 2;
const FORMATTED_LENGTH: usize = RAW_HEX_LENGTH + 4;
const FORMATTED_SEPARATORS: [usize; 4] = [8, 13, 18, 23];
const HEX: &[u8; 16] = b"0123456789abcdef";

/// A 128-bit UUID stored in the byte order used by Eden's UUID API.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
#[repr(transparent)]
pub struct Uuid([u8; BYTE_COUNT]);

/// An all-zero UUID, equivalent to Eden's `InvalidUUID`.
pub const INVALID_UUID: Uuid = Uuid([0; BYTE_COUNT]);

/// Errors produced while parsing a UUID string.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseUuidError {
    InvalidLength { length: usize },
    InvalidHexDigit { index: usize, byte: u8 },
}

impl fmt::Display for ParseUuidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLength { length } => write!(f, "UUID text has invalid length {length}"),
            Self::InvalidHexDigit { index, byte } => {
                write!(f, "invalid hexadecimal byte 0x{byte:02x} at index {index}")
            }
        }
    }
}

impl std::error::Error for ParseUuidError {}

impl Uuid {
    /// Construct a UUID directly from its 16 stored bytes.
    pub const fn from_bytes(bytes: [u8; BYTE_COUNT]) -> Self {
        Self(bytes)
    }

    /// Return the UUID's 16 stored bytes.
    pub const fn as_bytes(&self) -> &[u8; BYTE_COUNT] {
        &self.0
    }

    /// Return whether this UUID is non-zero, matching Eden's `IsValid`.
    pub const fn is_valid(&self) -> bool {
        !self.is_invalid()
    }

    /// Return whether this UUID is all zero, matching Eden's `IsInvalid`.
    pub const fn is_invalid(&self) -> bool {
        let mut i = 0;
        while i < BYTE_COUNT {
            if self.0[i] != 0 {
                return false;
            }
            i += 1;
        }
        true
    }

    /// Parse 32 raw hexadecimal digits or Eden's 36-byte grouped form.
    ///
    /// For compatibility with the upstream implementation, the four separator
    /// positions in the 36-byte form are skipped without validating that they
    /// contain hyphens. Hex digits accept either case; a `0x` prefix is not
    /// accepted.
    pub fn parse(text: &str) -> Result<Self, ParseUuidError> {
        let bytes = text.as_bytes();
        let formatted = match bytes.len() {
            RAW_HEX_LENGTH => false,
            FORMATTED_LENGTH => true,
            length => return Err(ParseUuidError::InvalidLength { length }),
        };

        let mut result = [0; BYTE_COUNT];
        let mut input = 0;
        for byte in &mut result {
            while formatted && FORMATTED_SEPARATORS.contains(&input) {
                input += 1;
            }
            let high = hex_value(bytes[input]).ok_or(ParseUuidError::InvalidHexDigit {
                index: input,
                byte: bytes[input],
            })?;
            input += 1;
            while formatted && FORMATTED_SEPARATORS.contains(&input) {
                input += 1;
            }
            let low = hex_value(bytes[input]).ok_or(ParseUuidError::InvalidHexDigit {
                index: input,
                byte: bytes[input],
            })?;
            input += 1;
            *byte = (high << 4) | low;
        }
        Ok(Self(result))
    }

    /// Return the 32-character lowercase hexadecimal representation.
    pub fn raw_string(&self) -> String {
        let mut output = String::with_capacity(RAW_HEX_LENGTH);
        for byte in self.0 {
            output.push(HEX[(byte >> 4) as usize] as char);
            output.push(HEX[(byte & 0x0f) as usize] as char);
        }
        output
    }

    /// Return the lowercase `8-4-4-4-12` representation.
    pub fn formatted_string(&self) -> String {
        let mut output = String::with_capacity(FORMATTED_LENGTH);
        for (index, byte) in self.0.iter().copied().enumerate() {
            if matches!(index, 4 | 6 | 8 | 10) {
                output.push('-');
            }
            output.push(HEX[(byte >> 4) as usize] as char);
            output.push(HEX[(byte & 0x0f) as usize] as char);
        }
        output
    }

    /// Return Eden's 64-bit UUID hash, using native-endian 64-bit loads.
    /// The Windows x64 target is little-endian, matching the original `memcpy`.
    pub fn hash64(&self) -> u64 {
        let upper = u64::from_ne_bytes(self.0[..8].try_into().expect("fixed UUID width"));
        let lower = u64::from_ne_bytes(self.0[8..].try_into().expect("fixed UUID width"));
        upper ^ lower.rotate_left(1)
    }

    /// Return the native-endian integer representation of the 16 stored bytes.
    /// On Eden's Windows x64 target this is the little-endian interpretation.
    pub fn as_u128(&self) -> u128 {
        u128::from_ne_bytes(self.0)
    }

    /// Create Eden's fixed `Eden Default UID` value.
    pub const fn make_default() -> Self {
        Self(*b"Eden Default UID")
    }

    /// Create a deterministic UUID using Eden's TinyMT32 parameters and seed.
    ///
    /// As in the original `GenerateRandomBytes`, the emitted byte stream follows
    /// the destination buffer's 4-byte alignment on the native target.
    pub fn make_random_with_seed(seed: u32) -> Self {
        let mut rng = TinyMt32::new(seed);
        let mut bytes = [0; BYTE_COUNT];
        rng.fill_bytes_like_eden(&mut bytes);
        Self(bytes)
    }

    /// Create a UUID from operating-system entropy, seeded through Eden's TinyMT.
    pub fn make_random() -> io::Result<Self> {
        let mut seed_bytes = [0; 4];
        fill_system_random(&mut seed_bytes)?;
        Ok(Self::make_random_with_seed(u32::from_ne_bytes(seed_bytes)))
    }

    /// Create an RFC 4122 version 4 UUID from operating-system entropy.
    pub fn make_random_rfc4122_v4() -> io::Result<Self> {
        let mut uuid = Self::make_random()?;
        uuid.0[8] = 0x80 | (uuid.0[8] & 0x3f);
        uuid.0[6] = 0x40 | (uuid.0[6] & 0x0f);
        Ok(uuid)
    }

    /// Create an RFC 4122 version 5 UUID from the first 16 bytes of a SHA-1 digest.
    /// This mirrors Eden's API, which accepts a fixed 16-byte span, not the full digest.
    pub fn make_rfc4122_v5(mut sha1_prefix: [u8; BYTE_COUNT]) -> Self {
        sha1_prefix[8] = 0x80 | (sha1_prefix[8] & 0x3f);
        sha1_prefix[6] = 0x50 | (sha1_prefix[6] & 0x0f);
        Self(sha1_prefix)
    }
}

impl From<[u8; BYTE_COUNT]> for Uuid {
    fn from(value: [u8; BYTE_COUNT]) -> Self {
        Self::from_bytes(value)
    }
}

impl From<Uuid> for [u8; BYTE_COUNT] {
    fn from(value: Uuid) -> Self {
        value.0
    }
}

impl FromStr for Uuid {
    type Err = ParseUuidError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.formatted_string())
    }
}

impl std::hash::Hash for Uuid {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash64());
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(windows)]
#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(
        algorithm: *mut core::ffi::c_void,
        buffer: *mut u8,
        buffer_len: u32,
        flags: u32,
    ) -> i32;
}

#[cfg(windows)]
fn fill_system_random(buffer: &mut [u8]) -> io::Result<()> {
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    let length = u32::try_from(buffer.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "random buffer too large"))?;
    // SAFETY: BCryptGenRandom accepts a null algorithm handle with the system-RNG flag;
    // `buffer` is a valid writable allocation of `length` bytes for the duration of the call.
    let status = unsafe {
        BCryptGenRandom(
            core::ptr::null_mut(),
            buffer.as_mut_ptr(),
            length,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status >= 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "BCryptGenRandom failed with NTSTATUS {status:#x}"
        )))
    }
}

#[cfg(unix)]
fn fill_system_random(buffer: &mut [u8]) -> io::Result<()> {
    use std::io::Read;

    std::fs::File::open("/dev/urandom")?.read_exact(buffer)
}

#[cfg(not(any(unix, windows)))]
fn fill_system_random(_buffer: &mut [u8]) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "operating-system random source is not implemented for this target",
    ))
}

struct TinyMt32 {
    state: [u32; 4],
}

impl TinyMt32 {
    const MAT1: u32 = 0x8f70_11ee;
    const MAT2: u32 = 0xfc78_ff1f;
    const TMAT: u32 = 0x3793_fdff;
    const MULT: u32 = 0x6c07_8965;
    const TOP_MASK: u32 = 0x7fff_ffff;

    fn new(seed: u32) -> Self {
        let mut rng = Self {
            state: [seed, Self::MAT1, Self::MAT2, Self::TMAT],
        };
        for i in 1..8 {
            let previous = rng.state[(i - 1) % 4];
            let mixed = previous ^ (previous >> 30);
            rng.state[i % 4] ^= mixed.wrapping_mul(Self::MULT).wrapping_add(i as u32);
        }
        if rng.state[0] & Self::TOP_MASK == 0
            && rng.state[1] == 0
            && rng.state[2] == 0
            && rng.state[3] == 0
        {
            rng.state = [
                u32::from(b'T'),
                u32::from(b'I'),
                u32::from(b'N'),
                u32::from(b'Y'),
            ];
        }
        for _ in 0..8 {
            rng.next_u32();
        }
        rng
    }

    fn next_u32(&mut self) -> u32 {
        let x0 = (self.state[0] & Self::TOP_MASK) ^ self.state[1] ^ self.state[2];
        let y0 = self.state[3];
        let x1 = x0 ^ x0.wrapping_shl(1);
        let y1 = y0 ^ (y0 >> 1) ^ x1;

        let state0 = self.state[1];
        let mut state1 = self.state[2];
        let mut state2 = x1 ^ y1.wrapping_shl(10);
        let state3 = y1;
        if y1 & 1 != 0 {
            state1 ^= Self::MAT1;
            state2 ^= Self::MAT2;
        }
        self.state = [state0, state1, state2, state3];

        let t1 = state0.wrapping_add(state2 >> 8);
        let mut t0 = state3 ^ t1;
        if t1 & 1 != 0 {
            t0 ^= Self::TMAT;
        }
        t0
    }

    fn fill_bytes_like_eden(&mut self, buffer: &mut [u8]) {
        if buffer.is_empty() {
            return;
        }
        let start = buffer.as_mut_ptr() as usize;
        let end = start + buffer.len();
        let aligned_start = (start + 3) & !3;
        let aligned_end = end & !3;
        let mut cursor = 0;

        if start < aligned_start {
            let count = (aligned_start - start).min(buffer.len());
            let random = self.next_u32().to_ne_bytes();
            buffer[..count].copy_from_slice(&random[..count]);
            cursor = count;
        }

        let aligned_count = aligned_end.saturating_sub(aligned_start);
        if aligned_count > 0 && cursor + aligned_count <= buffer.len() {
            let (chunks, _) = buffer[cursor..cursor + aligned_count].as_chunks_mut::<4>();
            for chunk in chunks {
                chunk.copy_from_slice(&self.next_u32().to_ne_bytes());
            }
            cursor += aligned_count;
        }

        if cursor < buffer.len() {
            let random = self.next_u32().to_ne_bytes();
            let remaining = buffer.len() - cursor;
            buffer[cursor..].copy_from_slice(&random[..remaining]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ParseUuidError, TinyMt32, Uuid, INVALID_UUID};

    const EXAMPLE: [u8; 16] = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ];

    #[test]
    fn parses_raw_and_formatted_strings_case_insensitively() {
        let raw = Uuid::parse("00112233445566778899AABBCCDDEEFF").unwrap();
        let formatted = Uuid::parse("00112233-4455-6677-8899-aabbccddeeff").unwrap();
        assert_eq!(raw, formatted);
        assert_eq!(raw.as_bytes(), &EXAMPLE);
    }

    #[test]
    fn matches_upstream_separator_skipping_behavior() {
        let parsed = Uuid::parse("00112233x4455_6677!8899?aabbccddeeff").unwrap();
        assert_eq!(parsed.as_bytes(), &EXAMPLE);
    }

    #[test]
    fn formats_canonical_lowercase_strings() {
        let uuid = Uuid::from_bytes(EXAMPLE);
        assert_eq!(uuid.raw_string(), "00112233445566778899aabbccddeeff");
        assert_eq!(
            uuid.formatted_string(),
            "00112233-4455-6677-8899-aabbccddeeff"
        );
        assert_eq!(uuid.to_string(), uuid.formatted_string());
    }

    #[test]
    fn rejects_invalid_length_and_hex_digits() {
        assert_eq!(
            Uuid::parse("0011").unwrap_err(),
            ParseUuidError::InvalidLength { length: 4 }
        );
        assert_eq!(
            Uuid::parse("00112233445566778899aabbccddeefg").unwrap_err(),
            ParseUuidError::InvalidHexDigit {
                index: 31,
                byte: b'g'
            }
        );
    }

    #[test]
    fn default_and_invalid_values_match_eden() {
        let default = Uuid::make_default();
        assert_eq!(default.as_bytes(), b"Eden Default UID");
        assert!(default.is_valid());
        assert_eq!(INVALID_UUID.as_bytes(), &[0; 16]);
        assert!(INVALID_UUID.is_invalid());
        assert!(!INVALID_UUID.is_valid());
    }

    #[test]
    fn hash_and_u128_match_little_endian_windows_x64_semantics() {
        let uuid = Uuid::from_bytes(EXAMPLE);
        let upper = u64::from_le_bytes(EXAMPLE[..8].try_into().unwrap());
        let lower = u64::from_le_bytes(EXAMPLE[8..].try_into().unwrap());
        assert_eq!(uuid.hash64(), upper ^ lower.rotate_left(1));
        assert_eq!(uuid.as_u128(), u128::from_le_bytes(EXAMPLE));
    }

    #[test]
    fn version_five_uses_digest_prefix_and_sets_rfc_bits() {
        let uuid = Uuid::make_rfc4122_v5(EXAMPLE);
        assert_eq!(&uuid.as_bytes()[..6], &EXAMPLE[..6]);
        assert_eq!(uuid.as_bytes()[6], 0x56);
        assert_eq!(uuid.as_bytes()[7], EXAMPLE[7]);
        assert_eq!(uuid.as_bytes()[8], 0x88);
        assert_eq!(&uuid.as_bytes()[9..], &EXAMPLE[9..]);
    }

    #[test]
    fn seeded_tinymt_matches_reference_output() {
        let mut rng = TinyMt32::new(1);
        let outputs = [
            0x97b6_d625,
            0x3a86_e2e1,
            0xdd73_05b1,
            0x8e4e_f1b0,
            0xd60a_5515,
            0xe3b7_51f6,
            0x7e07_3136,
            0x82e5_df8b,
        ];
        for expected in outputs {
            assert_eq!(rng.next_u32(), expected);
        }
    }

    #[test]
    fn rfc_v4_has_version_and_variant_bits() {
        let uuid = Uuid::make_random_rfc4122_v4().unwrap();
        assert_eq!(uuid.as_bytes()[6] >> 4, 4);
        assert_eq!(uuid.as_bytes()[8] >> 6, 2);
    }
}

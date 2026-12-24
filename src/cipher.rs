//! Decrypting audio files.

use std::fmt;

use aes::Aes128;
use ctr::Ctr128BE;
use ctr::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};

/// Decrypts one audio file. `Debug` does not print it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StreamKey([u8; 16]);

impl StreamKey {
    /// Read the 32 hex digits the service sends. `None` for anything else.
    pub(crate) fn from_hex(text: &str) -> Option<Self> {
        let digits = text.trim().as_bytes();
        if digits.len() != 32 {
            return None;
        }

        let mut key = [0; 16];
        for (byte, pair) in key.iter_mut().zip(digits.as_chunks::<2>().0) {
            let high = char::from(pair[0]).to_digit(16)?;
            let low = char::from(pair[1]).to_digit(16)?;
            *byte = u8::try_from(high << 4 | low).ok()?;
        }

        Some(Self(key))
    }

    /// The raw AES-128 key, for a decryptor of your own. The mode is CTR, with a
    /// big-endian 128-bit counter that starts at 0.
    #[must_use]
    pub const fn expose(&self) -> &[u8; 16] {
        &self.0
    }

    /// A decryptor for data that starts at byte `offset` of the file. Use 0 for a
    /// whole file, and the start of the range for a ranged request.
    #[must_use]
    pub fn decryptor(&self, offset: u64) -> StreamDecryptor {
        let mut cipher = Ctr128BE::<Aes128>::new(&self.0.into(), &[0; 16].into());
        cipher.seek(offset);

        StreamDecryptor(cipher)
    }
}

impl fmt::Debug for StreamKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StreamKey(<redacted>)")
    }
}

/// Decrypts a file piece by piece, in order. Made by [`StreamKey::decryptor`].
pub struct StreamDecryptor(Ctr128BE<Aes128>);

impl StreamDecryptor {
    /// Decrypt the next piece in place. A piece can have any length.
    pub fn decrypt(&mut self, piece: &mut [u8]) {
        self.0.apply_keystream(piece);
    }

    /// Continue at byte `offset` of the file, after a seek.
    pub fn seek(&mut self, offset: u64) {
        self.0.seek(offset);
    }
}

impl fmt::Debug for StreamDecryptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StreamDecryptor(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "000102030405060708090a0b0c0d0e0f";

    /// `openssl enc -aes-128-ctr -K 000102030405060708090a0b0c0d0e0f -iv 0 -nosalt`
    /// of 40 zero bytes.
    const KEYSTREAM: [u8; 40] = [
        0xc6, 0xa1, 0x3b, 0x37, 0x87, 0x8f, 0x5b, 0x82, 0x6f, 0x4f, 0x81, 0x62, 0xa1, 0xc8, 0xd8,
        0x79, 0x73, 0x46, 0x13, 0x95, 0x95, 0xc0, 0xb4, 0x1e, 0x49, 0x7b, 0xbd, 0xe3, 0x65, 0xf4,
        0x2d, 0x0a, 0x49, 0xd6, 0x87, 0x53, 0x99, 0x9b, 0xa6, 0x8c,
    ];

    #[test]
    fn the_keystream_is_what_openssl_makes() {
        let mut data = [0; 40];
        let key = StreamKey::from_hex(KEY).expect("a key");
        key.decryptor(0).decrypt(&mut data);

        assert_eq!(data, KEYSTREAM);
    }

    #[test]
    fn decryption_can_start_and_continue_anywhere() {
        let key = StreamKey::from_hex(KEY).expect("a key");

        let mut tail = [0; 23];
        let mut decryptor = key.decryptor(17);
        // In uneven pieces, across a block boundary.
        let (first, rest) = tail.split_at_mut(5);
        decryptor.decrypt(first);
        decryptor.decrypt(rest);
        assert_eq!(tail, KEYSTREAM[17..]);

        let mut again = [0; 8];
        decryptor.seek(3);
        decryptor.decrypt(&mut again);
        assert_eq!(again, KEYSTREAM[3..11]);
    }

    #[test]
    fn a_key_is_32_hex_digits() {
        assert_eq!(
            StreamKey::from_hex(&KEY.to_uppercase()),
            StreamKey::from_hex(KEY)
        );
        for broken in ["", "00", &KEY[1..], "zz0102030405060708090a0b0c0d0e0f"] {
            assert_eq!(StreamKey::from_hex(broken), None, "{broken:?}");
        }
    }

    #[test]
    fn debug_does_not_leak_the_key() {
        let key = StreamKey::from_hex(KEY).expect("a key");

        assert_eq!(format!("{key:?}"), "StreamKey(<redacted>)");
    }
}

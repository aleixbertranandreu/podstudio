//! The headphones' own proximity keys.
//!
//! Headphones announce themselves from a random address that changes every few minutes, and
//! hide their exact battery in an encrypted block. Once connected, they hand over the two
//! keys that solve both: one tells which addresses are theirs, the other opens the block.

use crate::aap::AAP_HEADER;
use crate::state::BatteryInfo;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use aes::Aes128;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Asks for both keys: identity (`0x01`) and encryption (`0x04`).
pub const PKT_REQUEST_KEYS: [u8; 8] = [0x04, 0x00, 0x04, 0x00, 0x30, 0x00, 0x05, 0x00];
pub const OP_KEYS: u16 = 0x0031;

const TAG_IDENTITY: u8 = 0x01;
const TAG_ENCRYPTION: u8 = 0x04;
const UNKNOWN_LEVEL: u8 = 0x7F;

/// A secret: `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Key([u8; 16]);

impl Key {
    pub fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(hidden)")
    }
}

impl Serialize for Key {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{:032x}", u128::from_be_bytes(self.0)))
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        if text.len() != 32 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(serde::de::Error::custom("expected 32 hex digits"));
        }
        u128::from_str_radix(&text, 16)
            .map(|n| Self(n.to_be_bytes()))
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProximityKeys {
    pub identity: Key,
    pub encryption: Key,
}

/// Whether a packet carries the keys. Such a packet must never be logged or shown.
pub fn is_keys(pkt: &[u8]) -> bool {
    pkt.len() >= 6 && pkt[..4] == AAP_HEADER && u16::from_le_bytes([pkt[4], pkt[5]]) == OP_KEYS
}

impl ProximityKeys {
    /// Reply: `04 00 04 00 31 00`, how many keys, and for each one its tag, its length
    /// (big-endian), a reserved byte and the key.
    pub fn parse(pkt: &[u8]) -> Option<Self> {
        if !is_keys(pkt) {
            return None;
        }
        let (&count, mut rest) = pkt[6..].split_first()?;
        let (mut identity, mut encryption) = (None, None);
        for _ in 0..count {
            let [tag, hi, lo, _reserved] = *rest.first_chunk::<4>()?;
            let len = usize::from(u16::from_be_bytes([hi, lo]));
            let key = rest.get(4..4 + len)?;
            rest = &rest[4 + len..];
            let key = <[u8; 16]>::try_from(key).ok().map(Key);
            match tag {
                TAG_IDENTITY => identity = key,
                TAG_ENCRYPTION => encryption = key,
                _ => {}
            }
        }
        Some(Self {
            identity: identity?,
            encryption: encryption?,
        })
    }

    /// Whether these headphones made up `address`: the last three bytes of a resolvable
    /// private address are a hash of the first three (`ah`, Bluetooth Core, Vol 3 Part H).
    pub fn owns(&self, address: &str) -> bool {
        let Some([r0, r1, r2, h0, h1, h2]) = parse_address(address) else {
            return false;
        };
        if r0 >> 6 != 0b01 {
            return false;
        }
        let mut key = self.identity.0;
        key.reverse();
        let mut block = [0u8; 16];
        block[13..].copy_from_slice(&[r0, r1, r2]);
        let mut block = block.into();
        Aes128::new(&key.into()).encrypt_block(&mut block);
        block[13..] == [h0, h1, h2]
    }

    /// Opens the encrypted block: battery of the main earbud, the other one and the case.
    /// `None` if it doesn't hold sensible levels, so a wrong key can't make up a reading.
    pub fn open(&self, sealed: &[u8; 16]) -> Option<[BatteryInfo; 3]> {
        let mut block = (*sealed).into();
        Aes128::new(&self.encryption.0.into()).decrypt_block(&mut block);
        let levels = [block[1], block[2], block[3]];
        levels
            .iter()
            .all(|b| matches!(b & 0x7F, 0..=100 | UNKNOWN_LEVEL))
            .then(|| levels.map(|b| BatteryInfo::from_percent(b & 0x7F, b & 0x80 != 0)))
    }
}

fn parse_address(address: &str) -> Option<[u8; 6]> {
    let mut out = [0u8; 6];
    let mut parts = address.split(':');
    for byte in &mut out {
        *byte = u8::from_str_radix(parts.next()?, 16).ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// Made-up headphones for tests.
#[cfg(any(test, feature = "test-keys"))]
pub mod testing {
    use super::*;

    pub fn keys() -> ProximityKeys {
        // Bluetooth Core, Vol 3 Part H, D.7 (`ah` sample data), in the byte order they send it.
        let mut identity = 0xec0234a357c8ad05341010a60a397d9b_u128.to_be_bytes();
        identity.reverse();
        ProximityKeys {
            identity: Key(identity),
            encryption: Key([0x5A; 16]),
        }
    }

    /// An address those keys resolve.
    pub const ADDRESS: &str = "70:81:94:0D:FB:AA";

    /// What the headphones answer to `PKT_REQUEST_KEYS`.
    pub fn reply() -> Vec<u8> {
        let mut pkt = vec![0x04, 0x00, 0x04, 0x00, 0x31, 0x00, 0x02];
        pkt.extend([0x01, 0x00, 0x10, 0x00]);
        pkt.extend(keys().identity.0);
        pkt.extend([0x04, 0x00, 0x10, 0x00]);
        pkt.extend(keys().encryption.0);
        pkt
    }

    pub fn seal(main: u8, other: u8, case: u8) -> [u8; 16] {
        let mut block = [0u8; 16];
        block[1..4].copy_from_slice(&[main, other, case]);
        let mut block = block.into();
        Aes128::new(&keys().encryption.0.into()).encrypt_block(&mut block);
        block.into()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{keys, reply, seal, ADDRESS};
    use super::*;

    #[test]
    fn reads_the_reply() {
        assert_eq!(ProximityKeys::parse(&reply()), Some(keys()));
        for len in 0..reply().len() {
            assert_eq!(ProximityKeys::parse(&reply()[..len]), None, "cut at {len}");
        }
        assert_eq!(ProximityKeys::parse(&PKT_REQUEST_KEYS), None);
    }

    /// The hash is the specification's sample: `ah(IRK, 0x708194) = 0x0dfbaa`.
    #[test]
    fn recognises_its_own_addresses() {
        assert!(keys().owns(ADDRESS));
        assert!(!keys().owns("70:81:94:0D:FB:AB"));
        assert!(!keys().owns("AA:BB:CC:DD:EE:03"), "not a resolvable address");
        assert!(!keys().owns(""));
    }

    #[test]
    fn opens_exact_levels() {
        let [main, other, case] = keys().open(&seal(87, 0x80 | 64, 11)).unwrap();
        assert_eq!((main.level, main.charging), (Some(87), false));
        assert_eq!((other.level, other.charging), (Some(64), true));
        assert_eq!((case.level, case.charging), (Some(11), false));
        // Away from the case: unknown, not 127%.
        assert_eq!(keys().open(&seal(87, 64, 0xFF)).unwrap()[2].level, None);
        assert_eq!(keys().open(&seal(87, 64, 110)), None);
    }

    #[test]
    fn keys_survive_a_round_trip_and_stay_out_of_logs() {
        let text = serde_json::to_string(&keys()).unwrap();
        assert_eq!(serde_json::from_str::<ProximityKeys>(&text).unwrap(), keys());
        assert!(!format!("{:?}", keys()).contains("5a5a"));
        assert!(serde_json::from_str::<Key>("\"+0000000000000000000000000000001\"").is_err());
    }
}

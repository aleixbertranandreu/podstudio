//! What custom Transparency sounds like, for each ear.
//!
//! It isn't part of AAP: headphones keep it in a characteristic of their own (`HANDLE`), as
//! 25 or 26 numbers. The layout was published by LibrePods; see docs/protocol.md.

use serde::{Deserialize, Serialize};

/// Bluetooth's attribute protocol, over classic Bluetooth.
pub const ATT_PSM: u16 = 0x001F;
pub const HANDLE: u16 = 0x0018;
/// The same characteristic, for when BlueZ has already found it.
pub const UUID: &str = "d5621cc1-f7ab-45db-9403-9eaf744d5390";

const EAR: usize = 12;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Ear {
    /// The hearing test's corrections. Kept as they are.
    #[serde(default)]
    pub eq: [f32; 8],
    /// How loud the world sounds, from -1 to 1.
    pub amplification: f32,
    /// From -1, darker, to 1, brighter.
    pub tone: f32,
    /// Voices in front stand out.
    pub conversation_boost: bool,
    /// How much of the background noise to leave out, from 0 to 1.
    pub noise_reduction: f32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Transparency {
    pub enabled: bool,
    pub left: Ear,
    pub right: Ear,
    /// How loud your own voice is. Only some models have it.
    #[serde(default)]
    pub own_voice: Option<f32>,
}

fn within(value: f32, low: f32) -> f32 {
    if value.is_finite() { value.clamp(low, 1.0) } else { 0.0 }
}

impl Ear {
    fn parse(n: &[f32]) -> Self {
        Self {
            eq: n[..8].try_into().unwrap_or_default(),
            amplification: n[8],
            tone: n[9],
            conversation_boost: n[10] > 0.5,
            noise_reduction: n[11],
        }
    }

    fn numbers(&self) -> impl Iterator<Item = f32> {
        let rest = [
            within(self.amplification, -1.0),
            within(self.tone, -1.0),
            f32::from(u8::from(self.conversation_boost)),
            within(self.noise_reduction, 0.0),
        ];
        self.eq.into_iter().chain(rest)
    }
}

impl Transparency {
    pub fn parse(data: &[u8]) -> Option<Self> {
        let n: Vec<f32> =
            data.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        if n.len() < 1 + 2 * EAR || n.iter().any(|v| !v.is_finite()) {
            return None;
        }
        Some(Self {
            enabled: n[0] > 0.5,
            left: Ear::parse(&n[1..]),
            right: Ear::parse(&n[1 + EAR..]),
            own_voice: n.get(1 + 2 * EAR).copied(),
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        std::iter::once(f32::from(u8::from(self.enabled)))
            .chain(self.left.numbers())
            .chain(self.right.numbers())
            .chain(self.own_voice)
            .flat_map(f32::to_le_bytes)
            .collect()
    }

    /// Takes the user's choices, leaving what the app doesn't show as it was.
    pub fn with(self, new: &Self) -> Self {
        Self {
            enabled: new.enabled,
            left: Ear { eq: self.left.eq, ..new.left },
            right: Ear { eq: self.right.eq, ..new.right },
            own_voice: self.own_voice,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(own_voice: Option<f32>) -> Transparency {
        let ear = Ear { eq: [1.5; 8], amplification: 0.25, tone: -0.5, conversation_boost: true, noise_reduction: 0.5 };
        Transparency { enabled: true, left: ear, right: Ear { amplification: -1.0, ..ear }, own_voice }
    }

    #[test]
    fn reads_back_what_it_writes() {
        for (own_voice, len) in [(None, 100), (Some(0.5), 104)] {
            let bytes = stored(own_voice).to_bytes();
            assert_eq!(bytes.len(), len);
            assert_eq!(Transparency::parse(&bytes), Some(stored(own_voice)));
            assert_eq!(Transparency::parse(&bytes[..96]), None);
        }
        // The left ear's loudness comes after the switch and its eight corrections.
        assert_eq!(stored(None).to_bytes()[36..40], 0.25f32.to_le_bytes());
    }

    #[test]
    fn only_sane_values_are_sent() {
        let mut wild = stored(None);
        wild.left.amplification = 9.0;
        wild.left.tone = f32::NAN;
        wild.right.noise_reduction = -3.0;
        let sent = Transparency::parse(&wild.to_bytes()).unwrap();
        assert_eq!((sent.left.amplification, sent.left.tone), (1.0, 0.0));
        assert_eq!(sent.right.noise_reduction, 0.0);
        let mut broken = stored(None).to_bytes();
        broken[36..40].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(Transparency::parse(&broken), None);
    }

    #[test]
    fn a_hearing_test_survives_changes() {
        let new = Transparency { enabled: false, ..Default::default() };
        let out = stored(Some(0.5)).with(&new);
        assert_eq!((out.left.eq, out.right.eq, out.own_voice), ([1.5; 8], [1.5; 8], Some(0.5)));
        assert_eq!((out.enabled, out.left.amplification), (false, 0.0));
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The MIDI message a pedal action sends. Encoding only: no device or writer.
use serde::{Deserialize, Serialize};

/// Shortest and longest delay between a press and its scheduled release.
pub const RELEASE_MS: std::ops::RangeInclusive<u16> = 10..=2000;
/// The delay that was a fixed constant before it became a setting.
pub const DEFAULT_RELEASE_MS: u16 = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MessageKind {
    #[default]
    ControlChange,
    NoteOn,
    NoteOff,
    ProgramChange,
}
impl MessageKind {
    pub const ALL: [Self; 4] = [
        Self::ControlChange,
        Self::NoteOn,
        Self::NoteOff,
        Self::ProgramChange,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::ControlChange => "Control Change",
            Self::NoteOn => "Note On",
            Self::NoteOff => "Note Off",
            Self::ProgramChange => "Program Change",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::ControlChange => Self::NoteOn,
            Self::NoteOn => Self::NoteOff,
            Self::NoteOff => Self::ProgramChange,
            Self::ProgramChange => Self::ControlChange,
        }
    }
    pub fn supports_release(self) -> bool {
        matches!(self, Self::ControlChange | Self::NoteOn)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Binding {
    pub enabled: bool,
    /// Human-facing MIDI channel, 1–16.
    pub channel: u8,
    pub kind: MessageKind,
    pub number: u8,
    pub value: u8,
    /// Optional release after `release_ms`: same CC, or Note Off for Note On.
    /// Standalone Note Off and Program Change have no release.
    pub release: Option<u8>,
    /// Delay before the release of a tap, [`RELEASE_MS`].
    pub release_ms: u16,
}
impl Default for Binding {
    fn default() -> Self {
        Self {
            enabled: false,
            channel: 1,
            kind: MessageKind::ControlChange,
            number: 0,
            value: 127,
            release: None,
            release_ms: DEFAULT_RELEASE_MS,
        }
    }
}
impl Binding {
    /// Range rules for stored data, enabled or not.
    ///
    /// # Errors
    /// Names the first field outside its range.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=16).contains(&self.channel) {
            return Err("Channel must be 1–16".into());
        }
        if self.number > 127 || self.value > 127 || self.release.is_some_and(|v| v > 127) {
            return Err("MIDI number and values must be 0–127".into());
        }
        if self.release.is_some() && !self.kind.supports_release() {
            return Err("Release is supported only for Control Change and Note On".into());
        }
        if !RELEASE_MS.contains(&self.release_ms) {
            return Err(format!(
                "Release delay must be {}–{} ms",
                RELEASE_MS.start(),
                RELEASE_MS.end()
            ));
        }
        Ok(())
    }

    /// Validate even deserialized data immediately before admission. No guessed
    /// manufacturer mapping; an enabled binding is an explicit user choice.
    ///
    /// # Errors
    /// Refuses a disabled binding or any value outside its range.
    pub fn messages(&self) -> Result<Vec<Vec<u8>>, String> {
        if !self.enabled {
            return Err("Binding is disabled".into());
        }
        self.validate()?;
        let channel = self.channel - 1;
        let status = match self.kind {
            MessageKind::ControlChange => 0xb0,
            MessageKind::NoteOn => 0x90,
            MessageKind::NoteOff => 0x80,
            MessageKind::ProgramChange => 0xc0,
        } | channel;
        let mut press = vec![status, self.number];
        if self.kind != MessageKind::ProgramChange {
            press.push(self.value);
        }
        let mut messages = vec![press];
        if let Some(value) = self.release {
            let status = if self.kind == MessageKind::NoteOn {
                0x80 | channel
            } else {
                status
            };
            messages.push(vec![status, self.number, value]);
        }
        Ok(messages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pedal_default_is_disabled_and_cannot_encode() {
        for action in crate::Profile::seed().actions {
            let crate::ActionKind::Pedal { binding } = action.kind else {
                panic!("seed is pedal-only")
            };
            assert!(binding.messages().is_err());
        }
        assert!(Binding::default().messages().is_err());
    }
    #[test]
    fn pedal_all_channels_numbers_and_message_kinds_encode_exactly() {
        for channel in 1..=16 {
            for number in 0..=127 {
                for (kind, status) in [
                    (MessageKind::ControlChange, 0xb0),
                    (MessageKind::NoteOn, 0x90),
                    (MessageKind::NoteOff, 0x80),
                    (MessageKind::ProgramChange, 0xc0),
                ] {
                    let binding = Binding {
                        enabled: true,
                        channel,
                        kind,
                        number,
                        value: 127,
                        release: None,
                        ..Default::default()
                    };
                    let mut expected = vec![status | (channel - 1), number];
                    if kind != MessageKind::ProgramChange {
                        expected.push(127);
                    }
                    assert_eq!(binding.messages().unwrap(), vec![expected]);
                }
            }
        }
    }
    #[test]
    fn pedal_releases_keep_channel_and_number_and_use_the_correct_status() {
        for (kind, press, release) in [
            (MessageKind::ControlChange, 0xbf, 0xbf),
            (MessageKind::NoteOn, 0x9f, 0x8f),
        ] {
            let binding = Binding {
                enabled: true,
                channel: 16,
                kind,
                number: 127,
                value: 64,
                release: Some(0),
                ..Default::default()
            };
            assert_eq!(
                binding.messages().unwrap(),
                [vec![press, 127, 64], vec![release, 127, 0]]
            );
        }
    }
    #[test]
    fn pedal_invalid_deserialized_ranges_and_release_kinds_refuse() {
        let valid = Binding {
            enabled: true,
            ..Default::default()
        };
        for binding in [
            Binding {
                channel: 0,
                ..valid.clone()
            },
            Binding {
                channel: 17,
                ..valid.clone()
            },
            Binding {
                number: 128,
                ..valid.clone()
            },
            Binding {
                value: 128,
                ..valid.clone()
            },
            Binding {
                release: Some(128),
                ..valid.clone()
            },
            Binding {
                kind: MessageKind::NoteOff,
                release: Some(0),
                ..valid.clone()
            },
            Binding {
                kind: MessageKind::ProgramChange,
                release: Some(0),
                ..valid.clone()
            },
        ] {
            assert!(binding.messages().is_err(), "{binding:?}");
        }
    }
    #[test]
    fn release_ms_bounds_are_inclusive_and_default_is_fifty() {
        let valid = Binding {
            enabled: true,
            release: Some(0),
            ..Default::default()
        };
        assert_eq!(valid.release_ms, 50);
        for ms in [10, 50, 2000] {
            let binding = Binding {
                release_ms: ms,
                ..valid.clone()
            };
            assert!(binding.messages().is_ok(), "{ms}");
        }
        for ms in [0, 9, 2001, u16::MAX] {
            let binding = Binding {
                release_ms: ms,
                ..valid.clone()
            };
            assert!(binding.validate().unwrap_err().contains("Release delay"));
            assert!(binding.messages().is_err());
        }
        // A binding stored before the delay was a setting reads the old constant.
        let old: Binding = serde_json::from_str(r#"{"enabled":true,"release":0}"#).unwrap();
        assert_eq!(old.release_ms, DEFAULT_RELEASE_MS);
    }
}

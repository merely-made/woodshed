//! Bounded proposals for a player's next practice material.
use crate::{pitch::PitchClass, progression::ChordRole};
use serde::{Deserialize, Serialize};

pub const MIN_ROLES: usize = 2;
pub const MAX_ROLES: usize = 8;
pub const MAX_MENU: usize = 24;
pub const REASON_MAX_BYTES: usize = 160;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Proposal {
    Pick {
        choice: u8,
    },
    Progression {
        key: PitchClass,
        scale: String,
        roles: Vec<ChordRole>,
        hold_bars: u8,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Wire")]
pub struct Suggestion {
    pub proposal: Proposal,
    pub reason: String,
}

impl Suggestion {
    /// Check hand-built proposals as well as decoded documents. Menu membership
    /// and catalog validity require context and are checked during admission.
    pub fn check_bounds(&self) -> Result<(), String> {
        if self.reason.is_empty() || self.reason.len() > REASON_MAX_BYTES {
            return Err(format!(
                "A reason requires 1 to {REASON_MAX_BYTES} UTF-8 bytes."
            ));
        }
        if let Proposal::Progression {
            key,
            roles,
            hold_bars,
            ..
        } = &self.proposal
        {
            if key.value() > 11 {
                return Err("Pitch class must be between 0 and 11.".into());
            }
            if !(MIN_ROLES..=MAX_ROLES).contains(&roles.len()) {
                return Err(format!(
                    "A progression requires {MIN_ROLES} to {MAX_ROLES} roles."
                ));
            }
            if roles.iter().any(|role| !(1..=7).contains(&role.degree)) {
                return Err("Scale degree must be between 1 and 7.".into());
            }
            if !(1..=8).contains(hold_bars) {
                return Err("Hold must be between 1 and 8 bars.".into());
            }
        }
        Ok(())
    }
}

// A single closed object on the wire. Flattening nested structs in serde
// would give up unknown-field rejection.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Wire {
    Pick {
        choice: u8,
        reason: String,
    },
    Progression {
        hold_bars: u8,
        key: PitchClass,
        reason: String,
        roles: Vec<ChordRole>,
        scale: String,
    },
}

// The decision grammar emits sorted object members, including the role objects.
// Keep that order in the ledger and replay serializers without changing the
// existing ChordRole format used by other musical documents.
impl Serialize for Suggestion {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        #[derive(Serialize)]
        struct Role {
            alteration: crate::progression::DegreeAlteration,
            degree: u8,
            quality: crate::progression::RoleQuality,
        }
        match &self.proposal {
            Proposal::Pick { choice } => {
                let mut wire = serializer.serialize_struct("Pick", 3)?;
                wire.serialize_field("choice", choice)?;
                wire.serialize_field("kind", "pick")?;
                wire.serialize_field("reason", &self.reason)?;
                wire.end()
            },
            Proposal::Progression {
                key,
                scale,
                roles,
                hold_bars,
            } => {
                let roles: Vec<_> = roles
                    .iter()
                    .map(|r| Role {
                        alteration: r.alteration,
                        degree: r.degree,
                        quality: r.quality,
                    })
                    .collect();
                let mut wire = serializer.serialize_struct("Progression", 6)?;
                wire.serialize_field("hold_bars", hold_bars)?;
                wire.serialize_field("key", key)?;
                wire.serialize_field("kind", "progression")?;
                wire.serialize_field("reason", &self.reason)?;
                wire.serialize_field("roles", &roles)?;
                wire.serialize_field("scale", scale)?;
                wire.end()
            },
        }
    }
}

impl TryFrom<Wire> for Suggestion {
    type Error = String;

    fn try_from(value: Wire) -> Result<Self, Self::Error> {
        let (proposal, reason) = match value {
            Wire::Pick { choice, reason } => (Proposal::Pick { choice }, reason),
            Wire::Progression {
                hold_bars,
                key,
                reason,
                roles,
                scale,
            } => (
                Proposal::Progression {
                    key,
                    scale,
                    roles,
                    hold_bars,
                },
                reason,
            ),
        };
        let suggestion = Self { proposal, reason };
        suggestion.check_bounds()?;
        Ok(suggestion)
    }
}

#[cfg(feature = "suggestion-schema")]
mod grammar;
#[cfg(feature = "suggestion-schema")]
pub use grammar::schema;

#[cfg(test)]
mod tests;

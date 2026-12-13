//! Durable identities shared by authored music records and their references.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! identity {
    ($name:ident) => {
        #[derive(
            Copy,
            Clone,
            Debug,
            Default,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            Serialize,
            Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(#[serde(with = "wire")] pub u128);

        impl std::str::FromStr for $name {
            type Err = uuid::Error;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                if let Ok(id) = value.parse::<u128>() {
                    return Ok(Self(id));
                }
                Uuid::parse_str(value).map(|id| Self(id.as_u128()))
            }
        }

        impl $name {
            pub const UNASSIGNED: Self = Self(0);

            pub fn fresh() -> Self {
                Self(Uuid::new_v4().as_u128())
            }

            pub fn is_assigned(self) -> bool {
                self != Self::UNASSIGNED
            }
        }
    };
}

identity!(CardId);
identity!(VersionId);
identity!(LineId);
identity!(SuggestionId);
identity!(WorkingSetId);
identity!(SavedSetId);
identity!(BarId);

// Counter IDs in existing standalone stores and exported references keep their
// original representation. UUIDs use the same lossless text on native and web.
mod wire {
    use serde::{Deserialize, Deserializer, Serializer};
    use uuid::Uuid;

    pub(super) fn serialize<S: Serializer>(id: &u128, serializer: S) -> Result<S::Ok, S::Error> {
        if let Ok(legacy) = u64::try_from(*id) {
            serializer.serialize_u64(legacy)
        } else {
            serializer.collect_str(&Uuid::from_u128(*id))
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<u128, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum WireId {
            Legacy(u64),
            Global(String),
        }
        match WireId::deserialize(deserializer)? {
            WireId::Legacy(id) => Ok(u128::from(id)),
            WireId::Global(id) => Uuid::parse_str(&id)
                .map(|id| id.as_u128())
                .map_err(serde::de::Error::custom),
        }
    }
}

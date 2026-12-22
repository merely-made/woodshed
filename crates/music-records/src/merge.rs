use crate::{Records, practice};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conflict {
    Records(BTreeSet<String>),
    Together(String),
}

pub fn merge(base: &Records, ours: &Records, theirs: &Records) -> Result<Records, Conflict> {
    let keys: BTreeSet<&String> = [base, ours, theirs]
        .into_iter()
        .flat_map(|records| records.0.keys())
        .collect();
    let mut merged = Records::default();
    let mut both = BTreeSet::new();
    for key in keys {
        let (was, here, there) = (base.0.get(key), ours.0.get(key), theirs.0.get(key));
        let kept = if here == there || there == was {
            here
        } else if here == was {
            there
        } else {
            both.insert(key.clone());
            continue;
        };
        if let Some(body) = kept {
            merged.0.insert(key.clone(), body.clone());
        }
    }
    if !both.is_empty() {
        return Err(Conflict::Records(both));
    }
    practice::validate(&merged).map_err(Conflict::Together)?;
    Ok(merged)
}

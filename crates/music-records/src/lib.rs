#![forbid(unsafe_code)]

pub mod practice;
pub mod projects;
pub mod recording;

use mere::session::SessionGraph;
use mere_records::keyed::Vocabulary;

pub use mere_records::keyed::{Conflict, Merging, Records};
pub use practice::{Practice, join, split};

pub const DOMAIN: &str = "music";
pub const PREFIX: &str = "mere://music/woodshed/";
pub const VOCABULARY: Vocabulary = Vocabulary {
    prefix: PREFIX,
    class: "https://mere.computer/ns/music#PracticeRecord",
    body: "https://mere.computer/ns/music#record",
};

#[derive(Clone, Copy, Debug, Default)]
pub struct Practising;

impl Merging for Practising {
    fn validate(&self, records: &Records) -> Result<(), String> {
        practice::validate(records)
    }

    fn is_grouped(&self, key: &str) -> bool {
        recording::holds(key)
    }

    fn merge_group(
        &self,
        shared: &[Records],
        ours: &Records,
        theirs: &Records,
    ) -> Result<Records, String> {
        recording::merge(shared, ours, theirs)
    }
}

pub fn read<G: SessionGraph>(graph: &G) -> Result<Records, String> {
    VOCABULARY.read(graph)
}

pub fn write<G: SessionGraph>(graph: &mut G, wanted: &Records) -> Result<(), String> {
    practice::validate(wanted)?;
    VOCABULARY.write(graph, wanted)
}

pub fn validate<G: SessionGraph>(graph: &G) -> Result<(), String> {
    practice::validate(&read(graph)?)?;
    projects::validate(&projects::VOCABULARY.read(graph)?)
}

#[cfg(test)]
mod tests;

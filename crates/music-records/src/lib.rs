#![forbid(unsafe_code)]

mod merge;
pub mod practice;

use mere::model::{Author, GraphScope, NodeProperty, ResourceNode};
use mere::session::SessionGraph;
use mere_records::{Held, HeldResource, class_variant, put_record, record_of};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeMap;

pub use merge::{Conflict, merge};
pub use practice::{Practice, join, split};

pub const DOMAIN: &str = "music";
pub const PREFIX: &str = "mere://music/woodshed/";
pub const NAMESPACE: &str = "https://mere.computer/ns/music#";
pub const CLASS: &str = "https://mere.computer/ns/music#PracticeRecord";
pub const BODY: &str = "https://mere.computer/ns/music#record";
pub const MAX_RECORD_BYTES: usize = 4 * 1024 * 1024;

const RDF_JSON: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#JSON";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Records(pub BTreeMap<String, Value>);

impl Records {
    pub fn put(&mut self, key: String, body: Value) -> Result<(), String> {
        match self.0.insert(key.clone(), body) {
            None => Ok(()),
            Some(_) => Err(format!("two music records are called {key}")),
        }
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<T, String> {
        let body = self.0.get(key).ok_or_else(|| format!("{key} is absent"))?;
        serde_json::from_value(body.clone()).map_err(|e| format!("{key}: {e}"))
    }

    pub fn of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = (&'a str, &'a Value)> + 'a {
        self.0.iter().filter_map(move |(key, body)| {
            let id = key.strip_prefix(kind)?.strip_prefix('/')?;
            Some((id, body))
        })
    }
}

pub fn read<G: SessionGraph>(graph: &G) -> Result<Records, String> {
    let held = Held::of(graph);
    let mut records = Records::default();
    for resource in &held.resources {
        match resource.iri.strip_prefix(PREFIX) {
            Some(key) => records.put(key.into(), body(key, resource)?)?,
            None if resource
                .properties
                .iter()
                .any(|p| p.predicate.starts_with(NAMESPACE)) =>
            {
                return Err("a practice statement belongs on a practice record".into());
            },
            None => {},
        }
    }
    if held.statements.iter().any(|s| s.from.starts_with(PREFIX)) {
        return Err("a practice record holds an unknown link".into());
    }
    Ok(records)
}

pub fn write<G: SessionGraph>(graph: &mut G, wanted: &Records) -> Result<(), String> {
    practice::validate(wanted)?;
    let held = read(graph)?;
    for (key, body) in &held.0 {
        if wanted.0.get(key) != Some(body) {
            let id = ResourceNode::for_term(&format!("{PREFIX}{key}")).id();
            SessionGraph::write_resource_record(graph, &Author::user(), id, None)?;
        }
    }
    for (key, body) in &wanted.0 {
        if held.0.get(key) != Some(body) {
            let text = canonical(body);
            if text.len() > MAX_RECORD_BYTES {
                return Err(format!("{key} is too large to keep"));
            }
            let iri = format!("{PREFIX}{key}");
            put_record(graph, record_of(&iri, CLASS, &[property(&iri, text)])?)?;
        }
    }
    if read(graph)? == *wanted {
        Ok(())
    } else {
        Err("the practice was not written whole".into())
    }
}

pub fn validate<G: SessionGraph>(graph: &G) -> Result<(), String> {
    practice::validate(&read(graph)?)
}

fn body(key: &str, resource: &HeldResource) -> Result<Value, String> {
    let [held] = resource.properties.as_slice() else {
        return Err(format!("{key} holds more or less than one body"));
    };
    if resource.classes != [class_variant(&resource.iri, CLASS)] || resource.facets.len() != 2 {
        return Err(format!("{key} holds other facts"));
    }
    if held.value.len() > MAX_RECORD_BYTES {
        return Err(format!("{key} is too large"));
    }
    let body: Value = serde_json::from_str(&held.value).map_err(|e| format!("{key}: {e}"))?;
    if *held != property(&resource.iri, canonical(&body)) {
        return Err(format!("{key} is not in its canonical form"));
    }
    Ok(body)
}

fn property(iri: &str, value: String) -> NodeProperty {
    NodeProperty {
        statement_id: format!("{iri}#record"),
        predicate: BODY.into(),
        value,
        datatype: Some(RDF_JSON.into()),
        lang: None,
        graph_scope: GraphScope::Default,
        provenance_iri: None,
        asserted_at_ms: None,
    }
}

pub(crate) fn canonical(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<_, _> = map.iter().collect();
            let fields: Vec<String> = sorted
                .into_iter()
                .map(|(name, value)| format!("{}:{}", Value::from(name.as_str()), canonical(value)))
                .collect();
            format!("{{{}}}", fields.join(","))
        },
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", items.join(","))
        },
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests;

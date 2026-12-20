use sceno_backdrops::SceneFacts;
use scenomise::document::SceneDocument;

pub fn to_djot(document: &SceneDocument) -> Result<String, String> {
    if !matches!(document.primary.facts, SceneFacts::TemplatedSequence(_)) {
        return Err("A progression block requires a templated sequence".into());
    }
    document.to_djot("progression")
}

pub fn from_djot(source: &str) -> Result<SceneDocument, String> {
    let document = SceneDocument::from_djot(source)?;
    if !matches!(document.primary.facts, SceneFacts::TemplatedSequence(_)) {
        return Err("Progression block did not contain a templated sequence".into());
    }
    Ok(document)
}

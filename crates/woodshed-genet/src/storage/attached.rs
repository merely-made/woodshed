use domain_store::DomainUse;
use music_records::{DOMAIN, Practising, VOCABULARY};

use super::{CUSTODY_APP, app_declaration};

pub const TITLE: &str = "Practice";

pub fn music() -> DomainUse<Practising> {
    DomainUse {
        app: CUSTODY_APP,
        declaration: app_declaration(),
        domain: DOMAIN,
        title: TITLE,
        vocabulary: VOCABULARY,
        rules: Practising,
    }
}

#[cfg(test)]
mod tests;

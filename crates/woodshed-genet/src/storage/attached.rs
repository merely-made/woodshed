use domain_store::DomainUse;
use music_records::{DOMAIN, Practising, VOCABULARY};

use super::{
    Attached, BindingAuthority, CUSTODY_APP, CustodyClientError, IdentityProvider, OpenedStore,
    PersonaId, ProfileId, StoreBinding, absolute_root, app_declaration, connect, device_directory,
    follows_the_persona, open_admitted, pending, validate_profile,
};
use domain_store::{Embedded, Resident, choices::Location};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const TITLE: &str = "Practice";
pub(crate) const WORKSPACE: &str = "practice";

pub(super) fn workspace_directory(root: &Path, owner: &str, location: Location) -> PathBuf {
    if location.is_personal() {
        return device_directory(root, owner);
    }
    // A new home may be opened before personal practice. Its contents must
    // not make initialize_owner see an unmarked, nonempty personal directory.
    location.local_path(root.join("personas").join("music").join(owner))
}

impl StoreBinding {
    pub(crate) fn workspace(&self) -> Result<Option<Location>, String> {
        self.resident
            .as_ref()
            .map(|(_, music)| music.location())
            .transpose()
    }

    pub(crate) fn remember(&self) -> Result<(), String> {
        if let Some((_, music)) = &self.resident {
            music.remember_workspace(WORKSPACE)?;
        }
        Ok(())
    }

    pub(crate) fn reopen(&self, location: Location) -> Result<OpenedStore, String> {
        let (endpoint, active) = self
            .resident
            .as_ref()
            .ok_or("File-only practice has no Mere.")?;
        let identity = match &self.authority {
            BindingAuthority::Custody(identity) if !identity.is_locked() => identity,
            _ => return Err("Unlock this persona to choose another Mere.".into()),
        };
        let profile = identity.profile().ok_or("No active practice persona.")?;
        self.validate_choice_identity(identity, profile)?;
        let opened = active.reopen_workspace(&music(), endpoint.clone(), WORKSPACE, location)?;
        if opened.location()? != location {
            return Err("The requested music workspace did not open.".into());
        }
        open_admitted(
            self.root.clone(),
            Some(profile),
            identity.clone(),
            Some((endpoint.clone(), opened)),
        )
    }

    pub(crate) fn confirm(&self, profile: &ProfileId, location: Location) -> Result<(), String> {
        if self.workspace()? != Some(location) {
            return Err("The selected music workspace changed before admission.".into());
        }
        match &self.authority {
            BindingAuthority::Custody(identity) => self.validate_choice_identity(identity, profile),
            #[cfg(test)]
            _ => Err("No resident in this profile.".into()),
        }
    }
}

pub(crate) fn recover(root: &Path, location: Location) -> Result<OpenedStore, String> {
    if !follows_the_persona(root) {
        return Err("File-only practice has no Mere.".into());
    }
    open_requested(root, None, Some(&Resident::configured()), Some(location))
}

pub(super) fn open_requested(
    root: &Path,
    profile: Option<&ProfileId>,
    resident: Option<&Resident>,
    selected: Option<Location>,
) -> Result<OpenedStore, String> {
    let root = absolute_root(root)?;
    let mut embedded = None;
    let identity = match (connect(profile, resident), resident) {
        (Err(CustodyClientError::Absent(_)), Some(resident)) => {
            embedded = Some(Embedded::start_workspace(
                &music(),
                resident,
                profile,
                WORKSPACE,
                selected,
            )?);
            connect(profile, Some(resident))
        },
        (connected, _) => connected,
    };
    let identity = Arc::new(identity.map_err(pending)?);
    validate_profile(&identity, profile)?;
    let attachment = match resident {
        Some(resident) => {
            let persona = PersonaId::for_master(&identity.master_public_key().to_bytes());
            let endpoint = resident.endpoint.clone();
            let mere = Attached::open_workspace(
                &music(),
                endpoint.clone(),
                Some(persona),
                embedded,
                WORKSPACE,
                selected,
            )?;
            Some((endpoint, mere))
        },
        None if selected.is_some() => return Err("File-only practice has no Mere.".into()),
        None => None,
    };
    open_admitted(root, profile, identity, attachment)
}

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

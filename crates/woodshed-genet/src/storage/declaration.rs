use ostiary::declaration::{
    AppDeclaration, CustodyOperation, CustodyUse, NamePattern, SaltPattern, SaltUse,
};

pub fn app_declaration() -> AppDeclaration {
    AppDeclaration {
        routes: vec![
            NamePattern::exact("custody"),
            NamePattern::exact("reservoir"),
            NamePattern::exact("mere/music"),
            NamePattern::prefix("mere/music/"),
        ],
        custody: CustodyUse {
            operations: [
                CustodyOperation::Status,
                CustodyOperation::Roster,
                CustodyOperation::WatchLock,
                CustodyOperation::Release,
                CustodyOperation::ChooseProfile,
            ]
            .into(),
            secrets: vec![SaltUse::persona(SaltPattern::Exact(
                "woodshed.practice-session.seal.v1".into(),
            ))],
            ..CustodyUse::default()
        },
        ..AppDeclaration::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ostiary::app_admission::{AppId, AppRouteId};
    use ostiary::declaration::{
        AppAuthority, AppGrant, AuthorityRefusal, CustodyOperation, SaltSource,
    };

    fn granted() -> AppAuthority {
        let declaration = app_declaration();
        declaration.validate().unwrap();
        let mut grant = AppGrant::new(AppId::new("woodshed"));
        grant.routes = declaration.routes.clone();
        grant.custody.operations = declaration.custody.operations.clone();
        grant.custody.secrets = declaration.custody.secrets.clone();
        AppAuthority::new(declaration, grant)
    }

    #[test]
    fn custody_and_the_music_mere_are_declared_but_vault_administration_is_not() {
        let authority = granted();
        for (route, declared) in [
            ("custody", true),
            ("reservoir", true),
            ("mere/music", true),
            ("mere/music/partition", true),
            ("mere/music-other/partition", false),
            ("mere/listening/partition", false),
            ("mere/divination", false),
            ("ambient/mere/music", false),
        ] {
            let route = AppRouteId::new(route).unwrap();
            assert_eq!(authority.declaration().declares_route(&route), declared);
        }
        for operation in [
            CustodyOperation::Status,
            CustodyOperation::Roster,
            CustodyOperation::WatchLock,
            CustodyOperation::Release,
            CustodyOperation::ChooseProfile,
        ] {
            authority.custody_operation(operation).unwrap();
        }
        for operation in [
            CustodyOperation::UnlockNative,
            CustodyOperation::CreateProfile,
            CustodyOperation::IssueStationGrant,
            CustodyOperation::Payload,
        ] {
            assert!(matches!(
                authority.custody_operation(operation),
                Err(AuthorityRefusal::Undeclared { .. })
            ));
        }
    }

    #[test]
    fn released_keys_stay_in_this_apps_persona_namespace() {
        let authority = granted();
        assert!(matches!(
            authority.salt(
                SaltSource::Persona,
                b"woodshed.practice-session.seal.v1.extra",
                true
            ),
            Err(AuthorityRefusal::Undeclared { .. })
        ));
        authority
            .salt(
                SaltSource::Persona,
                b"woodshed.practice-session.seal.v1",
                true,
            )
            .unwrap();
        assert!(matches!(
            authority.salt(SaltSource::Persona, b"hocket/handoff/v2/session", true),
            Err(AuthorityRefusal::Undeclared { .. })
        ));
        assert!(matches!(
            authority.salt(
                SaltSource::Wallet,
                b"woodshed.practice-session.seal.v1",
                true
            ),
            Err(AuthorityRefusal::Undeclared { .. })
        ));
    }

    #[test]
    fn a_declaration_cannot_grant_itself_custody() {
        let authority = AppAuthority::new(app_declaration(), AppGrant::new(AppId::new("woodshed")));
        assert!(matches!(
            authority.custody_operation(CustodyOperation::Release),
            Err(AuthorityRefusal::NotGranted { .. })
        ));
        assert!(matches!(
            authority.salt(
                SaltSource::Persona,
                b"woodshed.practice-session.seal.v1",
                true
            ),
            Err(AuthorityRefusal::NotGranted { .. })
        ));
    }
}

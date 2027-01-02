use super::*;
use eidetic::pack::{PackHeader, Part, SignedPack, WASM_COMPONENT};
use mere_resident::authority_guest::{AuthorityReview, GuestStore, POWER};
use mere_resident::domain_client::DomainClient;
use personae::InMemoryProvider;

const NAME: &str = "woodshed-music-authority";

fn component(domain: &str) -> Vec<u8> {
    let supplied = match domain {
        DOMAIN => "WOODSHED_MUSIC_AUTHORITY_WASM",
        "listening" => "WOODSHED_LISTENING_AUTHORITY_WASM",
        _ => panic!("Unexpected authority domain"),
    };
    if let Some(path) = std::env::var_os(supplied) {
        return std::fs::read(path).expect("read the supplied authority component");
    }
    let guest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../authority-guest");
    let mut cargo = Command::new("cargo");
    cargo
        .current_dir(&guest)
        .args(["build", "--release", "--target", "wasm32-wasip2"]);
    if domain != DOMAIN {
        cargo.args(["--features", domain]);
    }
    for (key, _) in std::env::vars() {
        let kept = ["CARGO_HOME", "CARGO_BUILD_JOBS"].contains(&key.as_str());
        if !kept
            && ["CARGO", "RUSTC", "RUSTUP", "RUSTFLAGS", "RUSTDOCFLAGS"]
                .iter()
                .any(|prefix| key.starts_with(prefix))
        {
            cargo.env_remove(key);
        }
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| guest.join("target"));
    std::fs::create_dir_all(&target).unwrap();
    let lease = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(target.join(".woodshed-authority.lock"))
        .unwrap();
    lease.lock().unwrap();
    cargo.env("CARGO_TARGET_DIR", &target);
    if let Some(build) = std::env::var_os("CARGO_BUILD_BUILD_DIR") {
        cargo.env("CARGO_BUILD_BUILD_DIR", build);
    }
    assert!(cargo.status().unwrap().success(), "the guest did not build");
    std::fs::read(target.join("wasm32-wasip2/release/woodshed_authority_guest.wasm")).unwrap()
}

fn review(domain: &str) -> AuthorityReview {
    let component = component(domain);
    let author = InMemoryProvider::from_seed([0x58; 32]);
    let mut header = PackHeader::participant(
        "https://example.test/packs/woodshed-music-authority",
        "1.0.0",
        "MIT",
        NAME,
    );
    header.scopes = vec![POWER.into()];
    header.parts = vec![Part::of(
        &format!("{NAME}.wasm"),
        WASM_COMPONENT,
        "application/wasm",
        &component,
    )];
    let pack = SignedPack::seal(&header, author.master_keypair()).unwrap();
    let hash = SignedPack::open(&pack).unwrap().address.to_hex();
    let review = AuthorityReview::prepare(&pack, &hash, &component).unwrap();
    assert_eq!(review.domain, domain);
    assert!(review.causal_history, "{domain} would stay on one device");
    review
}

#[test]
fn redshanks_validator_lets_its_library_sync() {
    review("listening");
}

pub fn install(shared_root: &Path, persona: PersonaId) {
    let store = GuestStore::at(shared_root, persona);
    review(DOMAIN)
        .approve(&store, AppId::new(CUSTODY_APP), false)
        .unwrap();
}

pub fn a_broken_practice_is_refused(resident: &Resident) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut client = DomainClient::open(
            &resident.endpoint,
            AppId::new(CUSTODY_APP),
            app_declaration(),
            DOMAIN,
        )
        .await
        .unwrap();
        let active = format!(
            "{}{}",
            music_records::PREFIX,
            music_records::practice::ACTIVE
        );
        // A new client can start on an empty session. Target the saved
        // practice explicitly so the deletion cannot succeed as a no-op.
        let lines = client.lines().await.unwrap();
        let mut practices = lines
            .iter()
            .filter(|line| !line.retired)
            .flat_map(|line| &line.heads)
            .filter(|head| {
                music_records::read(&head.graph)
                    .unwrap()
                    .0
                    .contains_key(music_records::practice::ACTIVE)
            });
        let practice = practices.next().expect("a saved practice");
        assert!(practices.next().is_none());
        let refused = client
            .edit_head(practice, |graph| {
                music_records::validate(graph).expect("valid practice before the edit");
                let id = mere::model::ResourceNode::for_term(&active).id();
                let author = mere::model::Author::user();
                mere::session::SessionGraph::write_resource_record(graph, &author, id, None)?;
                assert!(
                    !music_records::read(graph)?
                        .0
                        .contains_key(music_records::practice::ACTIVE)
                );
                assert!(
                    music_records::validate(graph).is_err(),
                    "the candidate must be invalid"
                );
                Ok(())
            })
            .await;
        assert!(refused.unwrap_err().contains("the resident refused"));
        client.close().await.unwrap();
    });
}

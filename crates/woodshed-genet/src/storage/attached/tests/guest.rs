use super::*;
use eidetic::pack::{PackHeader, Part, SignedPack, WASM_COMPONENT};
use mere_resident::authority_guest::{AuthorityReview, GuestStore, POWER};
use mere_resident::domain_client::DomainClient;
use personae::InMemoryProvider;

const NAME: &str = "woodshed-music-authority";

fn component(domain: &str) -> Vec<u8> {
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
    let target = guest.join("target").join(domain);
    cargo.env("CARGO_TARGET_DIR", &target);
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
        let refused = client
            .edit(TITLE, |graph| {
                let id = mere::model::ResourceNode::for_term(&active).id();
                let author = mere::model::Author::user();
                mere::session::SessionGraph::write_resource_record(graph, &author, id, None)
            })
            .await;
        assert!(refused.unwrap_err().contains("the resident refused"));
        client.close().await.unwrap();
    });
}

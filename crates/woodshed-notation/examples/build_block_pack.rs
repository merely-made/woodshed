use eidetic::pack::{PackHeader, Part, SignedPack, WASM_COMPONENT};
use personae::{IdentityProvider, InMemoryProvider};

fn arg(name: &str) -> String {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| panic!("usage: build_block_pack --component F --seed-file F --out F (missing {name})"))
}

fn main() {
    let component = std::fs::read(arg("--component")).expect("read the component");
    let hex = std::fs::read_to_string(arg("--seed-file")).expect("read the seed file");
    let hex = hex.trim();
    assert_eq!(hex.len(), 64, "the seed is 32 bytes as 64 hex digits");
    let mut seed = [0u8; 32];
    for (i, b) in seed.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex seed");
    }
    let author = InMemoryProvider::from_seed(seed);
    let mut header = PackHeader::participant(
        "https://mere.computer/packs/woodshed-blocks",
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_LICENSE"),
        "woodshed-blocks",
    );
    header.scopes = vec!["power:block-adapter".into()];
    header.parts = vec![Part::of("woodshed-blocks.wasm", WASM_COMPONENT, "application/wasm", &component)];
    let bytes = SignedPack::seal(&header, author.master_keypair()).expect("seal the pack");
    let pack = SignedPack::open(&bytes).expect("reopen the pack");
    std::fs::write(arg("--out"), &bytes).expect("write the pack");
    println!("pack {} bytes, address {}", bytes.len(), pack.address);
}

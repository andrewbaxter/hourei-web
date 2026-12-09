//! The TypeScript declaration generated from build.rs must match the committed
//! copy that site/style.js and site/style_test.js are written against.
#[test]
fn committed_declaration_matches_generated() {
    let generated = include_str!(concat!(env!("OUT_DIR"), "/style_export.d.ts"));
    let committed =
        std::fs::read_to_string(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../site/style_export.d.ts"),
        ).expect("site/style_export.d.ts");
    assert_eq!(
        committed,
        generated,
        "site/style_export.d.ts is stale; run `cargo build -p horei-explorer` in a writable tree and commit it"
    );
}

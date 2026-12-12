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

#[test]
fn committed_icons_match_generated() {
    let generated = include_str!(concat!(env!("OUT_DIR"), "/icons.js"));
    let committed =
        std::fs::read_to_string(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../site/icons.js"),
        ).expect("site/icons.js");
    assert_eq!(
        committed,
        generated,
        "site/icons.js is stale; run `cargo build -p horei-explorer` in a writable tree and commit it"
    );
}

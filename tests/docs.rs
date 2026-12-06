const CONFIG_RS: &str = include_str!("../src/config.rs");
const CONFIG_DOC: &str = include_str!("../docs/configuration.md");
const README: &str = include_str!("../README.md");

fn raw_profile_fields() -> Vec<&'static str> {
    let body = CONFIG_RS
        .split("struct RawProfile {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("RawProfile in src/config.rs");
    body.lines()
        .filter_map(|l| l.trim().split_once(':').map(|(name, _)| name.trim()))
        .collect()
}

fn documented_keys() -> Vec<&'static str> {
    let table = CONFIG_DOC
        .split("## Keys")
        .nth(1)
        .and_then(|rest| rest.split("\n\n").nth(1))
        .expect("a Keys table in docs/configuration.md");
    table
        .lines()
        .skip(2)
        .filter_map(|row| row.split('`').nth(1))
        .collect()
}

#[test]
fn every_config_key_is_documented_and_no_other() {
    let fields = raw_profile_fields();
    let keys = documented_keys();
    assert!(fields.len() > 10, "{fields:?}");
    assert_eq!(
        keys, fields,
        "docs/configuration.md keys must match RawProfile, in order"
    );
}

#[test]
fn every_docs_page_is_linked_from_the_readme() {
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/docs")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            README.contains(&format!("](docs/{name})")),
            "{name} is not linked"
        );
    }
}

//! The text files in an `AppImage`: `.desktop` files and `AppStream` metadata. What `GLib` made of
//! the same ones, tests/programs/appimage.py checks through the program.

use formats::appstream::{self, Found};
use formats::desktop;
use proptest::prelude::*;

fn name(text: &str) -> Option<String> {
    let [name] = desktop::entry(text.as_bytes(), ["Name"]);
    name
}

fn found(version: &str) -> Found {
    Found::Version(version.to_owned())
}

#[test]
fn a_key_counts_in_its_group_only() {
    let text = "[Other]\nName=a\n[Desktop Entry]\nName=b\nName[de]=c\n[More]\nName=d\n";
    assert_eq!(name(text).as_deref(), Some("b"));
}

#[test]
fn escapes_are_undone_and_unknown_ones_refused() {
    assert_eq!(name("[Desktop Entry]\nName=a\\sb\\\\s\\n").as_deref(), Some("a b\\s\n"));
    assert_eq!(name("[Desktop Entry]\nName=a\\qb"), None);
    assert_eq!(name("[Desktop Entry]\nName=a\\"), None);
}

#[test]
fn a_malformed_line_makes_all_of_it_unreadable() {
    let good = "[Desktop Entry]\nName=a\n";
    assert_eq!(name(good).as_deref(), Some("a"));
    for bad in ["words", "=value", "Na[me=x", "[unclosed", "[]", "[a[b]"] {
        assert_eq!(name(&format!("{good}{bad}\n")), None, "{bad}");
    }
    assert_eq!(name("Name=early\n[Desktop Entry]\nName=a\n"), None);
}

#[test]
fn only_a_release_among_the_releases_counts() {
    let release = "<release version='1'/>";
    let version = |xml: String| appstream::version(xml.as_bytes());
    assert_eq!(version(format!("<c><releases>{release}</releases></c>")), found("1"));
    for elsewhere in [
        format!("<c>{release}</c>"),
        format!("<c><other>{release}</other></c>"),
        format!("<c><releases/><x>{release}</x></c>"),
        format!("<c><releases><x>{release}</x></releases></c>"),
        format!("<c><releases><!--{release}--></releases></c>"),
        format!("<c><releases><![CDATA[{release}]]></releases></c>"),
    ] {
        assert_eq!(version(elsewhere.clone()), Found::Nothing, "{elsewhere}");
    }
}

#[test]
fn a_version_before_the_damage_counts_and_none_after_it() {
    assert_eq!(appstream::version(b"<c><releases><release version='1'/><\xff"), found("1"));
    for broken in
        ["", "<c>", "<c></d>", "<c a=1/>", "<c a='&no;'/>", "<c><releases><release version='1'"]
    {
        assert_eq!(appstream::version(broken.as_bytes()), Found::Broken, "{broken}");
    }
    let after = "<c></x><releases><release version='1'/></releases></c>";
    assert_eq!(appstream::version(after.as_bytes()), Found::Broken);
}

/// Pieces that mean something to one of the readers, in any order.
fn pieces() -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec![
        "<",
        ">",
        "/",
        "=",
        "'",
        "\"",
        "&",
        ";",
        "#",
        "x",
        "[",
        "]",
        "\\",
        "\n",
        " ",
        "é",
        "<!--",
        "-->",
        "<![CDATA[",
        "]]>",
        "<?",
        "?>",
        "<!D",
        "c",
        "releases",
        "<release version='1'",
        "[Desktop Entry]\n",
        "Name",
        "&#x41;",
        "\0",
    ]);
    prop::collection::vec(piece, 0..60).prop_map(|pieces| pieces.concat())
}

proptest! {
    #[test]
    fn any_text_has_an_answer(text in pieces()) {
        let found = appstream::version(text.as_bytes());
        prop_assert!(!text.is_empty() || found == Found::Broken);
        prop_assert!(name(&text).is_none() || text.contains("Name"));
    }

    #[test]
    fn any_value_comes_back(value in "[^\\\\\\p{C}\\s]([^\\\\\\p{C}]*)") {
        let read = name(&format!("[Desktop Entry]\nName={value}\n"));
        prop_assert_eq!(read.as_deref(), Some(value.as_str()));
        let escaped = value.replace('&', "&amp;").replace('<', "&lt;").replace('\'', "&apos;");
        let xml = format!("<c><releases><release version='{escaped}'/></releases></c>");
        prop_assert_eq!(appstream::version(xml.as_bytes()), Found::Version(value));
    }
}

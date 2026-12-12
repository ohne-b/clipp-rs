use std::{env, fs, path::PathBuf};

// Only the browser needs a DOM video surface for a hovered tile. Add its
// geometry binding to a build-local copy, leaving the desktop UI untouched.
fn main() {
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let ui = format!("{}/../../apps/dashboard/ui", env!("CARGO_MANIFEST_DIR")).replace('\\', "/");
    let mut library = include_str!("../../apps/dashboard/ui/features/library.slint")
        .replace("\"../", &format!("\"{ui}/features/../"));
    for (anchor, addition) in [
        (
            "component Tile inherits Rectangle {",
            include_str!("hover.slint"),
        ),
        (
            "for card[index] in group.cards: Tile {",
            "
            clip-top: toolbar.absolute-position.y + toolbar.height + 4px;
            clip-bottom: root.absolute-position.y + root.height - 4px;",
        ),
    ] {
        assert_eq!(
            library.matches(anchor).count(),
            1,
            "Missing Slint hook: {anchor}"
        );
        library = library.replace(anchor, &format!("{anchor}\n{addition}"));
    }
    library.push_str("\nexport global BrowserPreview { callback layout(string, length, length, length, length, length, length, length, length, length, bool); }");
    fs::write(output.join("library.slint"), library).unwrap();
    let app = include_str!("../../apps/dashboard/ui/app.slint")
        .replace("\"../../../assets/", &format!("\"{ui}/../../../assets/"))
        .replace("\"features/library.slint\"", "\"library.slint\"")
        .replace("\"features/", &format!("\"{ui}/features/"))
        .replace("\"shell/", &format!("\"{ui}/shell/"))
        .replace("\"shared/", &format!("\"{ui}/shared/"));
    let entry = output.join("app.slint");
    fs::write(
        &entry,
        format!("{app}\nexport {{ BrowserPreview }} from \"library.slint\";"),
    )
    .unwrap();
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config(entry, config)
        .expect("compile the desktop dashboard for the browser preview");
}

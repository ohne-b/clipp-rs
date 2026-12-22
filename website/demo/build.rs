use std::{env, fs, path::PathBuf};

// The browser overlays a DOM video on the hovered card. Only override the
// library view, resolving all other imports from the original dashboard UI.
fn main() {
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut library = include_str!("../../apps/dashboard/ui/features/library.slint").to_owned();
    for (marker, code) in [
        ("/* @demo-hover */", include_str!("hover.slint")),
        (
            "/* @demo-viewport */",
            "clip-top: toolbar.absolute-position.y + toolbar.height + 4px;
             clip-bottom: root.absolute-position.y + root.height - 4px;",
        ),
    ] {
        assert_eq!(library.matches(marker).count(), 1, "Expected one {marker}");
        library = library.replace(marker, code);
    }
    library.push_str("\nexport global BrowserPreview { callback layout(string, length, length, length, length, length, length, length, length, length, bool); }");
    fs::create_dir_all(output.join("features")).unwrap();
    fs::write(output.join("features/library.slint"), library).unwrap();
    let entry = output.join("app.slint");
    fs::write(
        &entry,
        concat!(
            include_str!("../../apps/dashboard/ui/app.slint"),
            "\nexport { BrowserPreview } from \"features/library.slint\";"
        ),
    )
    .unwrap();
    let config = slint_build::CompilerConfiguration::new()
        .with_include_paths(vec![
            "../../apps/dashboard/ui".into(),
            "../../apps/dashboard/ui/features".into(),
        ])
        .with_style("fluent-dark".into())
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config(entry, config)
        .expect("compile the desktop dashboard for the browser preview");
}

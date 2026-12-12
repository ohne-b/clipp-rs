fn main() {
    if std::env::var("TARGET").unwrap().ends_with("windows-msvc") {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTUAC:level='asInvoker' uiAccess='false'");
    }
    println!("cargo:rerun-if-changed=../../assets/clipp.rc");
    println!("cargo:rerun-if-changed=../../assets/clipp.ico");
    embed_resource::compile("../../assets/clipp.rc", ["CLIPP_DASHBOARD"])
        .manifest_optional()
        .expect("embed dashboard icon");
    slint_build::compile_with_config(
        "ui/app.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent-dark".into()),
    )
    .expect("compile dashboard interface");
}

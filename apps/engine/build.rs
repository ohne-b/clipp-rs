fn main() {
    if std::env::var("TARGET").unwrap().ends_with("windows-msvc") {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTUAC:level='asInvoker' uiAccess='false'");
        println!(
            "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
    let path = "../../assets/update-key.pub";
    println!("cargo:rerun-if-changed={path}");
    println!("cargo:rerun-if-env-changed=CLIPP_UPDATE_PUBLIC_KEY");
    let key = std::env::var("CLIPP_UPDATE_PUBLIC_KEY")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| std::fs::read_to_string(path).unwrap_or_default());
    // A malformed or multiline value must never emit a second Cargo directive.
    let key = key.trim();
    let key = if key.len() == 56
        && key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))
    {
        key
    } else {
        ""
    };
    println!("cargo:rustc-env=CLIPP_UPDATE_PUBLIC_KEY={key}");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=../../assets/clipp.rc");
        println!("cargo:rerun-if-changed=../../assets/clipp.ico");
        embed_resource::compile("../../assets/clipp.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("compile clipp-rs icon and version information");
    }
}

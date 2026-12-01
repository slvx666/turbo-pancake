fn main() {
    // Executable icon; the tray icon and the window icon are loaded from it / the PNG.
    turbo_pancake_win_icon::embed(std::path::Path::new("../../assets/icon/turbo-pancake.ico"));
    // Pinned update keys and the release version are baked in (ADR 0016).
    println!("cargo:rerun-if-env-changed=TURBO_PANCAKE_UPDATE_PUBKEYS");
    println!("cargo:rerun-if-env-changed=TURBO_PANCAKE_BUILD_VERSION");
    // A release for one server: its default address and private CA (docs/DEPLOY-TLS.md).
    // Set only at build time, never committed.
    println!("cargo:rerun-if-env-changed=TURBO_PANCAKE_DEFAULT_SERVER");
    println!("cargo:rerun-if-env-changed=TURBO_PANCAKE_DEFAULT_SERVER_CA");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let dest = out.join("default-server-ca.pem");
    match std::env::var_os("TURBO_PANCAKE_DEFAULT_SERVER_CA") {
        Some(p) => {
            println!(
                "cargo:rerun-if-changed={}",
                std::path::Path::new(&p).display()
            );
            std::fs::copy(&p, &dest).expect("TURBO_PANCAKE_DEFAULT_SERVER_CA: cannot read the CA");
        }
        None => std::fs::write(&dest, b"").expect("CA placeholder"),
    }
    embed_stickers(&out);
    slint_build::compile("ui/main.slint").expect("failed to compile Slint UI");
}

/// The sticker pack is embedded into the executable when present (FEATURES_PLAN:
/// Telegram-like stickers, sent by id). It is third-party art, so it is never in the
/// repository: `assets/stickers/` is git-ignored (or `TURBO_PANCAKE_STICKERS_DIR`), with
/// `stickers.json` = `{"stickers":[{"id","code","w","h","hidden"?}]}` and `<id>.webp`.
/// Without it the build has no stickers and received ones show as a text placeholder.
fn embed_stickers(out: &std::path::Path) {
    println!("cargo:rerun-if-env-changed=TURBO_PANCAKE_STICKERS_DIR");
    let dir = std::env::var_os("TURBO_PANCAKE_STICKERS_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("../../assets/stickers"));
    println!("cargo:rerun-if-changed={}", dir.display());
    let manifest = dir.join("stickers.json");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let mut code = String::from("pub static STICKERS: &[Sticker] = &[\n");
    if let Ok(text) = std::fs::read_to_string(&manifest) {
        let json: serde_json::Value = serde_json::from_str(&text).expect("stickers.json");
        for s in json["stickers"].as_array().into_iter().flatten() {
            let id = s["id"].as_str().unwrap_or("");
            let valid = !id.is_empty()
                && id.len() <= 32
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            let file = dir.join(format!("{id}.webp"));
            if !valid || !file.is_file() {
                continue;
            }
            let file = std::fs::canonicalize(&file).expect("sticker path");
            let file = file.to_string_lossy();
            let file = file.trim_start_matches(r"\\?\");
            code.push_str(&format!(
                "    Sticker {{ id: {:?}, code: {:?}, width: {}, height: {}, hidden: {}, bytes: include_bytes!({:?}) }},\n",
                id,
                s["code"].as_str().unwrap_or(id),
                s["w"].as_u64().unwrap_or(128),
                s["h"].as_u64().unwrap_or(128),
                s["hidden"].as_bool().unwrap_or(false),
                file
            ));
        }
    }
    code.push_str("];\n");
    std::fs::write(out.join("stickers.rs"), code).expect("stickers.rs");
}

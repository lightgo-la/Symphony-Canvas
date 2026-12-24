fn main() {
    // Named, or any file written in the package folder (a log) built everything again.
    for path in ["build.rs", "Cargo.toml", "assets/app.ico", "src/locales"] {
        println!("cargo:rerun-if-changed={path}");
    }
    pack_locales();
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico");
        res.set("ProductName", "Symphony Canvas");
        res.set(
            "FileDescription",
            "Symphony Canvas - Multi-Prompt AI Canvas",
        );
        res.set(
            "LegalCopyright",
            "Copyright (c) 2026 yhlee. Licensed under Apache-2.0.",
        );
        if let Err(e) = res.compile() {
            eprintln!("icon resource skipped: {e}");
        }
    }
}

/// Packs `src/locales/*.json` (Korean key to text) for the program: the keys once, and each
/// language's texts in the keys' order, compressed. Compiled in as they are, the files were
/// a quarter of the program (8.5 MB, the same 2,700 keys 32 times). `i18n::locale` reads
/// what this writes.
fn pack_locales() {
    use std::collections::{BTreeMap, BTreeSet};
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let mut tables: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for entry in std::fs::read_dir("src/locales").expect("src/locales") {
        let path = entry.expect("src/locales").path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let code = path
            .file_stem()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        let text = std::fs::read_to_string(&path).expect("a locale file");
        let table =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        tables.insert(code, table);
    }
    let keys: BTreeSet<&String> = tables.values().flat_map(|t| t.keys()).collect();
    // Parted by NUL, which no text holds; a text a language lacks is a lone \u{1}.
    let packed = |list: Vec<&str>| -> Vec<u8> {
        use std::io::Write as _;
        assert!(list.iter().all(|s| !s.contains('\0')), "a NUL in a text");
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(list.join("\0").as_bytes()).expect("in memory");
        z.finish().expect("in memory")
    };
    let write = |name: &str, bytes: &[u8]| std::fs::write(out.join(name), bytes).expect("OUT_DIR");
    write(
        "locale_keys.z",
        &packed(keys.iter().map(|k| k.as_str()).collect()),
    );
    let mut code = String::from(
        "const PACKED_KEYS: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/locale_keys.z\"));\n\
         fn packed_texts(code: &str) -> Option<&'static [u8]> {\n    Some(match code {\n",
    );
    for (lang, table) in &tables {
        let texts = keys
            .iter()
            .map(|k| table.get(*k).map_or("\u{1}", String::as_str))
            .collect();
        write(&format!("locale_{lang}.z"), &packed(texts));
        code.push_str(&format!(
            "        {lang:?} => include_bytes!(concat!(env!(\"OUT_DIR\"), \"/locale_{lang}.z\")),\n"
        ));
    }
    code.push_str("        _ => return None,\n    })\n}\n");
    write("locales.rs", code.as_bytes());
}

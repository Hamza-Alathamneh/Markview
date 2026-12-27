//! Rebuild Markview's bundled Crossnote engine from a local MPE 0.8.40 extension.
use sha2::{Digest, Sha256};
use std::{env, error::Error, fs, io, path::Path};

const VERSION: &str = "0.8.40";
const PATCHES: [(&str, &str); 2] = [
    ("main:()=>Jvn,", "Notebook:()=>dfa,setBuildDirectory:()=>$yn,defaultConfig:()=>$jt,loadHTML:()=>GU.load,main:()=>Jvn,"),
    ("var Xvn=hv($vn());(0,Xvn.main)();", "module.exports=$vn();"),
];

fn patch(original: &str) -> Result<String, &'static str> {
    let mut code = original.to_owned();
    for (from, to) in PATCHES {
        if code.matches(from).count() != 1 { return Err("Unexpected Crossnote bundle shape"); }
        code = code.replacen(from, to, 1);
    }
    Ok(code)
}

fn assets(source: &Path, target: &Path) -> io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_str(), Some("server-app" | "webview" | "electron-webview" | "remarkable")) {
            continue;
        }
        let to = target.join(name);
        let kind = entry.file_type()?;
        if kind.is_dir() {
            assets(&entry.path(), &to)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn vendor(source: &Path, target: &Path) -> Result<(), Box<dyn Error>> {
    let package: serde_json::Value = serde_json::from_slice(&fs::read(source.join("package.json"))?)?;
    if package["version"] != VERSION {
        return Err("Expected Markdown Preview Enhanced 0.8.40".into());
    }
    let input = "out/native/crossnote-serve.js";
    let original = fs::read_to_string(source.join(input))?;
    let engine = patch(&original)?;
    let provenance = serde_json::json!({
        "source": "https://github.com/shd101wyy/vscode-markdown-preview-enhanced",
        "source_version": VERSION, "source_file": input,
        "source_sha256": hash(&original), "engine_sha256": hash(&engine),
        "changes": ["Expose Notebook, setBuildDirectory, defaultConfig and loadHTML exports.",
                    "Replace CLI autorun with CommonJS exports."]
    });
    assets(&source.join("crossnote"), &target.join("assets"))?;
    fs::copy(source.join("out/native/xhr-sync-worker.js"), target.join("xhr-sync-worker.js"))?;
    fs::copy(source.join("LICENSE.md"), target.join("LICENSE.md"))?;
    fs::write(target.join("engine.cjs"), engine)?;
    fs::write(target.join("PROVENANCE.json"), format!("{provenance:#}\n"))?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let dir = env::args_os().nth(1).ok_or("Expected a local MPE extension directory")?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("markview-files/vendor/crossnote");
    vendor(Path::new(&dir), &target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_bundle_round_trip() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("markview-files/vendor/crossnote");
        let engine = fs::read_to_string(dir.join("engine.cjs")).unwrap();
        let meta: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("PROVENANCE.json")).unwrap()).unwrap();
        let mut source = engine.clone();
        for (from, to) in PATCHES { source = source.replacen(to, from, 1); }
        assert_eq!(hash(&source), meta["source_sha256"]);
        assert_eq!(patch(&source).unwrap(), engine);
        assert_eq!(hash(&engine), meta["engine_sha256"]);
        assert!(patch(&engine).is_err());
    }
}

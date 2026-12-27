use anyhow::{anyhow, Context, Result};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tree_sitter::wasmtime::Engine;
use tree_sitter::Language;
use tree_sitter::WasmStore;

#[derive(Clone, Debug)]
pub struct GrammarSpec {
    pub language: &'static str,
    pub download_url: Option<&'static str>,
}

/// Map a file extension to a Tree-sitter language name.
pub fn language_for_path(path: &str) -> Option<&'static str> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())?;
    Some(match ext.as_str() {
        "md" | "markdown" | "mdx" => "markdown",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "go" => "go",
        "rs" => "rust",
        "py" | "pyi" => "python",
        "sql" => "sql",
        "yml" | "yaml" => "yaml",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "rb" => "ruby",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "cs" => "c_sharp",
        "php" => "php",
        "tf" | "tfvars" | "hcl" => "terraform",
        "sh" | "bash" => "bash",
        "html" | "htm" => "html",
        "css" => "css",
        "lua" => "lua",
        "scala" | "sc" => "scala",
        "ex" | "exs" => "elixir",
        _ => return None,
    })
}

pub fn grammar_spec(language: &str) -> GrammarSpec {
    let download_url = match language {
        "markdown" => Some(
            "https://github.com/tree-sitter-grammars/tree-sitter-markdown/releases/download/v0.5.1/tree-sitter-markdown.wasm",
        ),
        "typescript" => Some(
            "https://github.com/tree-sitter/tree-sitter-typescript/releases/download/v0.23.2/tree-sitter-typescript.wasm",
        ),
        "tsx" => Some(
            "https://github.com/tree-sitter/tree-sitter-typescript/releases/download/v0.23.2/tree-sitter-tsx.wasm",
        ),
        "javascript" => Some(
            "https://github.com/tree-sitter/tree-sitter-javascript/releases/download/v0.25.0/tree-sitter-javascript.wasm",
        ),
        "go" => Some(
            "https://github.com/tree-sitter/tree-sitter-go/releases/download/v0.25.0/tree-sitter-go.wasm",
        ),
        "rust" => Some(
            "https://github.com/tree-sitter/tree-sitter-rust/releases/download/v0.24.2/tree-sitter-rust.wasm",
        ),
        "python" => Some(
            "https://github.com/tree-sitter/tree-sitter-python/releases/download/v0.25.0/tree-sitter-python.wasm",
        ),
        "sql" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/sql/tree-sitter-sql.wasm"),
        "yaml" => Some(
            "https://github.com/tree-sitter-grammars/tree-sitter-yaml/releases/download/v0.7.2/tree-sitter-yaml.wasm",
        ),
        "json" => Some(
            "https://github.com/tree-sitter/tree-sitter-json/releases/download/v0.24.8/tree-sitter-json.wasm",
        ),
        "toml" => Some(
            "https://github.com/tree-sitter-grammars/tree-sitter-toml/releases/download/v0.7.0/tree-sitter-toml.wasm",
        ),
        "terraform" => Some(
            "https://unpkg.com/tree-sitter-wasm@2.0.2/out/terraform/tree-sitter-terraform.wasm",
        ),
        "ruby" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/ruby/tree-sitter-ruby.wasm"),
        "java" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/java/tree-sitter-java.wasm"),
        "kotlin" => {
            Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/kotlin/tree-sitter-kotlin.wasm")
        }
        "swift" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/swift/tree-sitter-swift.wasm"),
        "c" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/c/tree-sitter-c.wasm"),
        "cpp" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/cpp/tree-sitter-cpp.wasm"),
        "c_sharp" => {
            Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/c_sharp/tree-sitter-c_sharp.wasm")
        }
        "php" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/php/tree-sitter-php.wasm"),
        "bash" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/bash/tree-sitter-bash.wasm"),
        "html" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/html/tree-sitter-html.wasm"),
        "css" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/css/tree-sitter-css.wasm"),
        "lua" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/lua/tree-sitter-lua.wasm"),
        "scala" => Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/scala/tree-sitter-scala.wasm"),
        "elixir" => {
            Some("https://unpkg.com/tree-sitter-wasm@2.0.2/out/elixir/tree-sitter-elixir.wasm")
        }
        _ => None,
    };
    GrammarSpec {
        language: language_static(language),
        download_url,
    }
}

fn language_static(language: &str) -> &'static str {
    match language {
        "markdown" => "markdown",
        "typescript" => "typescript",
        "tsx" => "tsx",
        "javascript" => "javascript",
        "go" => "go",
        "rust" => "rust",
        "python" => "python",
        "sql" => "sql",
        "yaml" => "yaml",
        "json" => "json",
        "toml" => "toml",
        "ruby" => "ruby",
        "java" => "java",
        "kotlin" => "kotlin",
        "swift" => "swift",
        "c" => "c",
        "cpp" => "cpp",
        "c_sharp" => "c_sharp",
        "php" => "php",
        "terraform" => "terraform",
        "bash" => "bash",
        "html" => "html",
        "css" => "css",
        "lua" => "lua",
        "scala" => "scala",
        "elixir" => "elixir",
        _ => "unknown",
    }
}

pub fn grammar_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(override_dir) = std::env::var("HIMO_GRAMMAR_DIR") {
        if !override_dir.is_empty() {
            dirs.push(PathBuf::from(override_dir));
        }
    }
    if let Some(cache) = dirs::cache_dir() {
        dirs.push(cache.join("himo").join("grammars"));
    } else if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".cache").join("himo").join("grammars"));
    }
    dirs
}

pub fn cache_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("HIMO_GRAMMAR_DIR") {
        if !override_dir.is_empty() {
            return PathBuf::from(override_dir);
        }
    }
    dirs::cache_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".cache")))
        .unwrap_or_else(|| PathBuf::from(".cache"))
        .join("himo")
        .join("grammars")
}

fn offline() -> bool {
    matches!(
        std::env::var("HIMO_OFFLINE").ok().as_deref(),
        Some("1" | "true" | "yes")
    )
}

fn find_wasm(language: &str) -> Option<PathBuf> {
    let filename = format!("{language}.wasm");
    for dir in grammar_search_dirs() {
        let candidate = dir.join(&filename);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn download_wasm(language: &str, url: &str) -> Result<PathBuf> {
    let dir = cache_dir();
    fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let dest = dir.join(format!("{language}.wasm"));
    let tmp = dir.join(format!("{language}.wasm.tmp"));
    let response = ureq::get(url)
        .call()
        .with_context(|| format!("download {language} grammar from {url}"))?;
    let mut reader = response.into_reader();
    let mut file = fs::File::create(&tmp)?;
    std::io::copy(&mut reader, &mut file)?;
    fs::rename(&tmp, &dest)?;
    Ok(dest)
}

pub fn load_wasm_bytes(language: &str) -> Result<Vec<u8>> {
    if let Some(path) = find_wasm(language) {
        return fs::read(&path).with_context(|| format!("read {}", path.display()));
    }
    let spec = grammar_spec(language);
    if offline() {
        return Err(anyhow!(
            "grammar `{language}.wasm` not found in {:?} and HIMO_OFFLINE is set",
            grammar_search_dirs()
        ));
    }
    let url = spec.download_url.ok_or_else(|| {
        anyhow!("no download URL for grammar `{language}`; place `{language}.wasm` in the grammar directory")
    })?;
    let path = download_wasm(language, url)?;
    fs::read(&path).with_context(|| format!("read {}", path.display()))
}

pub struct GrammarLoader {
    engine: Engine,
    store: WasmStore,
    languages: HashMap<String, Language>,
}

impl GrammarLoader {
    pub fn new() -> Result<Self> {
        let engine = Engine::default();
        let store = WasmStore::new(&engine).map_err(|e| anyhow!("wasm store: {e:?}"))?;
        Ok(Self {
            engine,
            store,
            languages: HashMap::new(),
        })
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn language(&mut self, name: &str) -> Result<Language> {
        if let Some(lang) = self.languages.get(name) {
            return Ok(lang.clone());
        }
        let bytes = load_wasm_bytes(name)?;
        let lang = self
            .store
            .load_language(name, &bytes)
            .map_err(|e| anyhow!("load wasm grammar `{name}`: {} ({:?})", e.message, e.kind))?;
        self.languages.insert(name.to_string(), lang.clone());
        Ok(lang)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_extensions() {
        assert_eq!(language_for_path("docs/billing.md"), Some("markdown"));
        assert_eq!(language_for_path("src/user.ts"), Some("typescript"));
        assert_eq!(language_for_path("src/app.tsx"), Some("tsx"));
        assert_eq!(language_for_path("main.go"), Some("go"));
        assert_eq!(language_for_path("lib.rs"), Some("rust"));
        assert_eq!(language_for_path("x.py"), Some("python"));
        assert_eq!(language_for_path("q.sql"), Some("sql"));
        assert_eq!(language_for_path("a.yaml"), Some("yaml"));
        assert_eq!(language_for_path("a.json"), Some("json"));
        assert_eq!(language_for_path("Cargo.toml"), Some("toml"));
        assert_eq!(language_for_path("infra/main.tf"), Some("terraform"));
        assert_eq!(language_for_path("infra/prod.tfvars"), Some("terraform"));
        assert_eq!(language_for_path("nomad/web.hcl"), Some("terraform"));
        assert_eq!(language_for_path("notes.txt"), None);
    }

    #[test]
    fn terraform_grammar_has_download_url() {
        let spec = grammar_spec("terraform");
        assert_eq!(spec.language, "terraform");
        assert_eq!(
            spec.download_url,
            Some(
                "https://unpkg.com/tree-sitter-wasm@2.0.2/out/terraform/tree-sitter-terraform.wasm"
            )
        );
    }

    #[test]
    fn auto_download_languages_have_urls() {
        for lang in [
            "markdown",
            "typescript",
            "tsx",
            "javascript",
            "go",
            "rust",
            "python",
            "sql",
            "yaml",
            "json",
            "toml",
            "terraform",
            "ruby",
            "java",
            "kotlin",
            "swift",
            "c",
            "cpp",
            "c_sharp",
            "php",
            "bash",
            "html",
            "css",
            "lua",
            "scala",
            "elixir",
        ] {
            let spec = grammar_spec(lang);
            assert_eq!(spec.language, lang);
            assert!(
                spec.download_url.is_some(),
                "{lang} should have an auto-download URL"
            );
        }
    }
}

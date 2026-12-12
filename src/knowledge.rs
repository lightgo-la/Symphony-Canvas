//! Knowledge bases: folders of the person's own documents, split into chunks, embedded, and
//! searched by meaning and by words together.
//!
//! A base is named in the settings (folders, file types, embedding provider and model).
//! Building it reads the files this app can read as text (plain text and code, docx,
//! xlsx, pptx, hwpx, and PDFs with text in them, read in a child process), cuts
//! them at line ends into chunks, and asks the provider for one vector per chunk. The
//! index lives next to the save file (`knowledge/<name>.json` + `.vec`). Rebuilding embeds
//! only files whose size, time or content changed; a different model or chunk size
//! rebuilds everything (vectors of two models do not compare).
//!
//! Search scores each chunk by cosine similarity with the query's vector plus the share
//! of the query's words it contains: names and codes are easy to miss by meaning alone.
//! The text is the person's own: it is not "outside text" for the trust checks.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::store::Provider;

/// Files read per build at most, and the folder depth walked.
const MAX_FILES: usize = 5000;
const MAX_DEPTH: usize = 12;
/// Texts sent per embedding request.
const BATCH: usize = 32;
/// Weight of word matches in the score (the rest is meaning).
const WORD_WEIGHT: f32 = 0.25;
/// Index format version.
const VERSION: u32 = 1;

/// One knowledge base as set up in the settings.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KbConfig {
    pub name: String,
    #[serde(default)]
    pub folders: Vec<String>,
    /// File extensions to read, comma-separated (empty: every readable kind).
    #[serde(default)]
    pub exts: String,
    #[serde(default = "default_provider")]
    pub provider: Provider,
    /// Embedding model (empty: the provider's default).
    #[serde(default)]
    pub model: String,
    /// Characters per chunk.
    #[serde(default = "default_chunk")]
    pub chunk_chars: u32,
    /// Names it had before: nodes outside the open canvas (sub-canvas files, other saved
    /// canvases, undo steps) still say the old one, and still find it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

fn default_provider() -> Provider {
    Provider::Local
}

fn default_chunk() -> u32 {
    1500
}

impl KbConfig {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            folders: Vec::new(),
            exts: String::new(),
            provider: default_provider(),
            model: String::new(),
            chunk_chars: default_chunk(),
            aliases: Vec::new(),
        }
    }

    pub fn model(&self) -> String {
        let m = self.model.trim();
        if m.is_empty() {
            default_model(self.provider).to_string()
        } else {
            m.to_string()
        }
    }

    fn wants(&self, path: &Path) -> bool {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if crate::attach::refusal(&path.to_string_lossy()).is_some() {
            return false;
        }
        let listed: Vec<String> = self
            .exts
            .split([',', ' ', ';'])
            .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        if listed.is_empty() {
            READABLE.contains(&ext.as_str())
        } else {
            listed.contains(&ext)
        }
    }
}

/// Kinds read when a base lists none.
const READABLE: &[&str] = &[
    "txt", "md", "csv", "tsv", "json", "jsonl", "yaml", "yml", "xml", "html", "htm", "log", "ini",
    "toml", "sql", "py", "rs", "js", "ts", "java", "c", "cpp", "h", "cs", "go", "docx", "xlsx",
    "pptx", "hwpx", "pdf",
];

/// Providers with an embedding API this app speaks.
pub const EMBEDDERS: [Provider; 3] = [Provider::Local, Provider::OpenAi, Provider::Gemini];

pub fn default_model(p: Provider) -> &'static str {
    match p {
        Provider::OpenAi => "text-embedding-3-small",
        Provider::Gemini => "gemini-embedding-001",
        _ => "embeddinggemma",
    }
}

/// US dollars per million input tokens (None: free or unknown).
pub fn price_per_mtok(p: Provider, model: &str) -> Option<f64> {
    match (p, model) {
        (Provider::Local, _) => Some(0.0),
        (Provider::OpenAi, "text-embedding-3-small") => Some(0.02),
        (Provider::OpenAi, "text-embedding-3-large") => Some(0.13),
        (Provider::Gemini, "gemini-embedding-001") => Some(0.15),
        _ => None,
    }
}

/// A file as indexed.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub modified: u64,
    pub sha: String,
}

/// A piece of a file: its first and last line (1-based) and text.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Chunk {
    pub file: usize,
    pub lines: (u32, u32),
    pub text: String,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Index {
    pub version: u32,
    pub provider: Option<Provider>,
    pub model: String,
    pub chunk_chars: u32,
    pub dims: usize,
    pub built: u64,
    pub files: Vec<FileEntry>,
    pub chunks: Vec<Chunk>,
    /// Files that could not be read, with why.
    #[serde(default)]
    pub skipped: Vec<(String, String)>,
    /// `chunks.len() * dims` unit-length values, kept in the `.vec` file.
    #[serde(skip)]
    pub vectors: Vec<f32>,
}

impl Index {
    fn vector(&self, i: usize) -> &[f32] {
        &self.vectors[i * self.dims..(i + 1) * self.dims]
    }

    /// Whether vectors of this index compare with ones made by `cfg`.
    fn same_space(&self, cfg: &KbConfig) -> bool {
        self.version == VERSION
            && self.provider == Some(cfg.provider)
            && self.model == cfg.model()
            && self.chunk_chars == cfg.chunk_chars
    }
}

/// Where a base's index lives (None: the OS gave no save path). A name the file system
/// cannot hold as it is gets a short hash of itself: "a b", "a.b" and "a_b" all became
/// `a_b.json`, and one base's build overwrote another's index. An index an older version
/// saved under the shared name is moved over by `adopt_legacy`; read from there, a base
/// "a b" that was never built showed the base "a_b"'s index as its own.
pub fn index_path(name: &str) -> Option<PathBuf> {
    Some(index_paths(name)?.0)
}

/// Moves each index an older version wrote for a name that is not file-safe ("a b" →
/// `a_b.json`) to that base's own file, when no base of `names` owns the file under its
/// own name ("a_b") and no base before it in `names` took it already. A file already at
/// the new place stays. Run with the bases of this PC when they are read.
pub fn adopt_legacy(names: &[&str]) {
    let mut taken: Vec<PathBuf> = Vec::new();
    for name in names {
        let Some((current, Some(legacy))) = index_paths(name) else {
            continue;
        };
        if current.exists() || !legacy.exists() || taken.iter().any(|t| same_file_name(t, &legacy))
        {
            continue;
        }
        let owned = names
            .iter()
            .any(|o| index_paths(o).is_some_and(|(p, _)| same_file_name(&p, &legacy)));
        taken.push(legacy.clone());
        if owned || current.with_extension("vec").exists() {
            continue;
        }
        if std::fs::rename(&legacy, &current).is_ok() {
            let _ = std::fs::rename(legacy.with_extension("vec"), current.with_extension("vec"));
        }
    }
}

/// The index file a build writes, and the one an older version wrote for a name that is
/// not file-safe.
fn index_paths(name: &str) -> Option<(PathBuf, Option<PathBuf>)> {
    let dir = crate::store::store_path()?.parent()?.join("knowledge");
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe == name {
        return Some((dir.join(format!("{safe}.json")), None));
    }
    let tag = &crate::skills::sha256_hex(name.as_bytes())[..8];
    Some((
        dir.join(format!("{safe}-{tag}.json")),
        Some(dir.join(format!("{safe}.json"))),
    ))
}

/// One file on this PC's file system (Windows does not tell case apart).
fn same_file_name(a: &std::path::Path, b: &std::path::Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// Moves a base's index to its new name (the index is found by name: renamed, the base
/// showed "no index yet" and its nodes failed). No index yet is fine.
///
/// `others` are the names of the other bases. The file an older version wrote for a name
/// that is not file-safe ("a b" → `a_b.json`) is taken only when no other base owns that
/// file under its own name ("a_b"): taken anyway, renaming "a b" moved "a_b"'s index. A
/// file already at the new place is never replaced (Windows renames over it, and names
/// differing only in case are one file there).
pub fn rename_index(old: &str, new: &str, others: &[&str]) -> Result<(), String> {
    let (Some((current, legacy)), Some((to, _))) = (index_paths(old), index_paths(new)) else {
        return Err("저장 위치를 알 수 없습니다".to_string());
    };
    let from = match legacy {
        Some(legacy) if !current.exists() && legacy.exists() => {
            let owned = others
                .iter()
                .any(|o| index_paths(o).is_some_and(|(p, _)| same_file_name(&p, &legacy)));
            if owned {
                return Ok(());
            }
            legacy
        }
        _ => current,
    };
    if same_file_name(&from, &to) || !from.exists() {
        return Ok(());
    }
    if to.exists() || to.with_extension("vec").exists() {
        return Err(format!(
            "{}: 이미 있는 색인을 덮어쓰지 않습니다",
            to.display()
        ));
    }
    std::fs::rename(&from, &to).map_err(|e| e.to_string())?;
    let (vec_from, vec_to) = (from.with_extension("vec"), to.with_extension("vec"));
    if vec_from.exists() {
        std::fs::rename(vec_from, vec_to).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn load(name: &str) -> Result<Index, String> {
    let path = index_path(name).ok_or("저장 위치를 알 수 없습니다")?;
    let text = std::fs::read_to_string(&path)
        .map_err(|_| format!("지식 묶음 '{name}'의 색인이 없습니다. 설정에서 색인을 만드세요"))?;
    let mut index: Index =
        serde_json::from_str(&text).map_err(|e| format!("색인을 읽지 못했습니다: {e}"))?;
    let raw = std::fs::read(path.with_extension("vec"))
        .map_err(|e| format!("색인 벡터를 읽지 못했습니다: {e}"))?;
    index.vectors = raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    if index.vectors.len() != index.chunks.len() * index.dims {
        return Err("색인이 손상되었습니다. 다시 만드세요".to_string());
    }
    Ok(index)
}

fn save(name: &str, index: &Index) -> Result<(), String> {
    let (path, _) = index_paths(name).ok_or("저장 위치를 알 수 없습니다")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut raw = Vec::with_capacity(index.vectors.len() * 4);
    for v in &index.vectors {
        raw.extend_from_slice(&v.to_le_bytes());
    }
    // Vectors first: a meta file is only ever next to the vectors it describes.
    let vec_path = path.with_extension("vec");
    write_atomic(&vec_path, &raw)?;
    let json = serde_json::to_vec(index).map_err(|e| e.to_string())?;
    write_atomic(&path, &json)?;
    // A save in the same clock tick as the last one may leave the files' modified times
    // as they were, so the kept copy goes with every save, not only when the times differ.
    forget_loaded(name);
    Ok(())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or("")
    ));
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

// ── Embedding ───────────────────────────────────────────────────

/// Reads the vectors out of an embedding response.
type Pick = fn(&serde_json::Value) -> Option<Vec<serde_json::Value>>;

/// Chunks of one file: first and last line, text.
type Pieces = Vec<((u32, u32), String)>;

/// Turns texts into vectors.
pub trait Embedder: Send + Sync {
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String>;

    /// The provider and model its vectors come from, when known: a query compares only
    /// with an index built the same way.
    fn space(&self) -> Option<(Provider, String)> {
        None
    }
}

impl Embedder for std::sync::Arc<dyn Embedder> {
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        (**self).embed(texts)
    }

    fn space(&self) -> Option<(Provider, String)> {
        (**self).space()
    }
}

/// An embedding API reached over HTTP.
#[derive(Clone)]
pub struct HttpEmbedder {
    pub provider: Provider,
    /// The provider's chat endpoint from the settings; the embedding path is derived.
    pub endpoint: String,
    pub key: Option<String>,
    pub model: String,
    pub timeout: Duration,
}

/// The part of an endpoint before its API path (`…/api/…`, `…/v1…`).
fn base_of(endpoint: &str, marks: &[&str]) -> String {
    let e = endpoint.trim().trim_end_matches('/');
    marks
        .iter()
        .find_map(|m| e.find(m).map(|at| e[..at].to_string()))
        .unwrap_or_else(|| e.to_string())
}

impl HttpEmbedder {
    pub fn url(&self) -> Result<String, String> {
        let endpoint = if self.endpoint.trim().is_empty() {
            self.provider.default_endpoint()
        } else {
            self.endpoint.as_str()
        };
        match self.provider {
            Provider::Local => Ok(format!(
                "{}/api/embed",
                base_of(endpoint, &["/api/", "/v1"])
            )),
            Provider::OpenAi => Ok(format!("{}/v1/embeddings", base_of(endpoint, &["/v1"]))),
            Provider::Gemini => Ok(format!(
                "{}/v1beta/models/{}:batchEmbedContents",
                base_of(endpoint, &["/v1beta", "/v1"]),
                self.model
            )),
            p => Err(format!(
                "{}에는 임베딩 API가 없습니다 (Ollama·OpenAI·Gemini를 쓰세요)",
                p.short()
            )),
        }
    }

    fn key(&self) -> Result<String, String> {
        if let Some(k) = self.key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            return Ok(k.to_string());
        }
        std::env::var(self.provider.key_env())
            .ok()
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| format!("{} 키가 없습니다", self.provider.short()))
    }
}

impl Embedder for HttpEmbedder {
    fn space(&self) -> Option<(Provider, String)> {
        Some((self.provider, self.model.clone()))
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        let url = self.url()?;
        let client = crate::http::api_client(self.timeout)?;
        let (req, pick): (_, Pick) = match self.provider {
            Provider::Local => (
                client.post(&url).json(&serde_json::json!({
                    "model": self.model, "input": texts, "truncate": true,
                })),
                |v| v["embeddings"].as_array().cloned(),
            ),
            Provider::OpenAi => (
                client
                    .post(&url)
                    .bearer_auth(self.key()?)
                    .json(&serde_json::json!({
                        "model": self.model, "input": texts,
                    })),
                |v| {
                    v["data"]
                        .as_array()
                        .map(|d| d.iter().map(|x| x["embedding"].clone()).collect())
                },
            ),
            _ => (
                client
                    .post(&url)
                    .header("x-goog-api-key", self.key()?)
                    .json(&serde_json::json!({
                        "requests": texts.iter().map(|t| serde_json::json!({
                            "model": format!("models/{}", self.model),
                            "content": {"parts": [{"text": t}]},
                        })).collect::<Vec<_>>(),
                    })),
                |v| {
                    v["embeddings"]
                        .as_array()
                        .map(|d| d.iter().map(|x| x["values"].clone()).collect())
                },
            ),
        };
        let resp = req.send().map_err(|e| format!("임베딩 요청 실패: {e}"))?;
        let status = resp.status().as_u16();
        let body = resp.text().unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(format!(
                "임베딩 API 오류({status}): {}",
                body.chars().take(300).collect::<String>()
            ));
        }
        let v: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| format!("임베딩 응답 해석 실패: {e}"))?;
        let rows = pick(&v).ok_or("임베딩 응답에 벡터가 없습니다")?;
        if rows.len() != texts.len() {
            return Err(format!(
                "임베딩 수가 맞지 않습니다 ({}개 보냄, {}개 받음)",
                texts.len(),
                rows.len()
            ));
        }
        rows.iter()
            .map(|r| {
                r.as_array()
                    .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect())
                    .ok_or_else(|| "임베딩 응답 형식이 다릅니다".to_string())
            })
            .collect()
    }
}

fn normalized(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 && norm.is_finite() {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
    v
}

// ── Building ────────────────────────────────────────────────────

/// What a build would do, counted without embedding anything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub files: usize,
    /// Files to embed again (new or changed).
    pub changed: usize,
    /// Chunks to embed and their rough tokens.
    pub chunks: usize,
    pub tokens: u64,
    pub skipped: usize,
}

impl Plan {
    pub fn usd(&self, cfg: &KbConfig) -> Option<f64> {
        price_per_mtok(cfg.provider, &cfg.model()).map(|p| p * self.tokens as f64 / 1e6)
    }
}

fn walk(dir: &Path, depth: usize, cfg: &KbConfig, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH || out.len() >= MAX_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(kind) = e.file_type() else { continue };
        // Links are not followed: a folder must not lead the index out of itself.
        if kind.is_symlink() {
            continue;
        }
        let path = e.path();
        if kind.is_dir() {
            walk(&path, depth + 1, cfg, out);
        } else if kind.is_file() && cfg.wants(&path) {
            out.push(path);
            if out.len() >= MAX_FILES {
                return;
            }
        }
    }
}

fn files_of(cfg: &KbConfig) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for f in &cfg.folders {
        let f = f.trim();
        if !f.is_empty() {
            walk(Path::new(f), 0, cfg, &mut out);
        }
    }
    out.sort();
    out.dedup();
    out
}

fn stamp(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some((meta.len(), modified))
}

/// Cuts text at line ends into pieces of about `size` characters; a line longer than that
/// is cut on its own. Empty pieces are dropped.
pub fn chunk_text(text: &str, size: usize) -> Vec<((u32, u32), String)> {
    let size = size.max(200);
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut first = 1u32;
    let mut count = 0usize;
    let flush = |buf: &mut String, first: u32, last: u32, out: &mut Vec<((u32, u32), String)>| {
        if !buf.trim().is_empty() {
            out.push(((first, last), buf.trim_end().to_string()));
        }
        buf.clear();
    };
    for (i, line) in text.lines().enumerate() {
        let n = i as u32 + 1;
        let len = line.chars().count();
        if count > 0 && count + len > size {
            flush(&mut buf, first, n - 1, &mut out);
            count = 0;
        }
        if count == 0 {
            first = n;
        }
        if len > size {
            let chars: Vec<char> = line.chars().collect();
            for part in chars.chunks(size) {
                buf.extend(part);
                flush(&mut buf, n, n, &mut out);
            }
            count = 0;
            continue;
        }
        buf.push_str(line);
        buf.push('\n');
        count += len + 1;
    }
    let last = text.lines().count() as u32;
    flush(&mut buf, first, last.max(first), &mut out);
    out
}

/// One file read for the index: its entry and chunks, or why it was skipped.
fn read_file(path: &Path, size: usize) -> Result<(String, Pieces), String> {
    let is_pdf = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    // Its size first: a folder's file of gigabytes was read whole (for its hash) before
    // the 20 MB / 64 MB limits turned it away, in the plan's count as well.
    let limit = if is_pdf {
        crate::pdftext::MAX_PDF_BYTES
    } else {
        crate::attach::max_bytes(&path.to_string_lossy())
    };
    let bytes = crate::attach::read_capped(path, limit)?;
    let sha = crate::skills::sha256_hex(&bytes);
    let text = if is_pdf {
        crate::pdftext::extract(path)?
    } else {
        crate::attach::text_of(&path.to_string_lossy(), &bytes)?
    };
    Ok((sha, chunk_text(&text, size)))
}

/// Counts what `build` would embed, reading files but calling nothing.
pub fn plan(cfg: &KbConfig, old: Option<&Index>) -> Plan {
    let mut plan = Plan::default();
    let reusable = old.filter(|o| o.same_space(cfg));
    for path in files_of(cfg) {
        plan.files += 1;
        let key = path.to_string_lossy().to_string();
        let st = stamp(&path);
        if let (Some(old), Some((size, modified))) = (reusable, st)
            && old
                .files
                .iter()
                .any(|f| f.path == key && f.size == size && f.modified == modified)
        {
            continue;
        }
        match read_file(&path, cfg.chunk_chars as usize) {
            Ok((_, chunks)) => {
                plan.changed += 1;
                plan.chunks += chunks.len();
                plan.tokens += chunks
                    .iter()
                    .map(|(_, t)| crate::estimate::rough_tokens(t))
                    .sum::<u64>();
            }
            Err(_) => plan.skipped += 1,
        }
    }
    plan
}

/// Builds the base's index, reusing what `old` already holds for unchanged files, and
/// saves it. `progress` hears "done/total" chunk counts.
pub fn build(
    cfg: &KbConfig,
    embedder: &dyn Embedder,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
) -> Result<Index, String> {
    let old = load(&cfg.name).ok().filter(|o| o.same_space(cfg));
    let mut index = Index {
        version: VERSION,
        provider: Some(cfg.provider),
        model: cfg.model(),
        chunk_chars: cfg.chunk_chars,
        dims: old.as_ref().map_or(0, |o| o.dims),
        built: crate::state::unix_now(),
        ..Index::default()
    };
    // Chunks whose vector is still to come: (index into chunks).
    let mut todo: Vec<usize> = Vec::new();
    let mut kept: Vec<Option<Vec<f32>>> = Vec::new();
    // The old index by path, and each old file's chunks: looking them up by scanning made
    // a rebuild files × chunks (5,000 × 200,000 is a billion steps).
    let old_files: std::collections::HashMap<&str, usize> = old
        .iter()
        .flat_map(|o| {
            o.files
                .iter()
                .enumerate()
                .map(|(i, f)| (f.path.as_str(), i))
        })
        .collect();
    let mut old_chunks: Vec<Vec<usize>> =
        vec![Vec::new(); old.as_ref().map_or(0, |o| o.files.len())];
    for (ci, c) in old.iter().flat_map(|o| o.chunks.iter().enumerate()) {
        if let Some(list) = old_chunks.get_mut(c.file) {
            list.push(ci);
        }
    }
    for path in files_of(cfg) {
        let key = path.to_string_lossy().to_string();
        let Some((size, modified)) = stamp(&path) else {
            continue;
        };
        let same = old.as_ref().and_then(|o| {
            old_files
                .get(key.as_str())
                .copied()
                .filter(|&i| o.files[i].size == size && o.files[i].modified == modified)
                .map(|i| (o, i))
        });
        if let Some((o, fi)) = same {
            let file = index.files.len();
            index.files.push(o.files[fi].clone());
            for &ci in &old_chunks[fi] {
                index.chunks.push(Chunk {
                    file,
                    ..o.chunks[ci].clone()
                });
                kept.push(Some(o.vector(ci).to_vec()));
            }
            continue;
        }
        match read_file(&path, cfg.chunk_chars as usize) {
            Ok((sha, chunks)) => {
                let file = index.files.len();
                index.files.push(FileEntry {
                    path: key,
                    size,
                    modified,
                    sha,
                });
                for (lines, text) in chunks {
                    todo.push(index.chunks.len());
                    index.chunks.push(Chunk { file, lines, text });
                    kept.push(None);
                }
            }
            Err(e) => index.skipped.push((key, e)),
        }
    }
    let total = todo.len();
    progress(0, total);
    for (done, group) in todo.chunks(BATCH).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            save_partial(&cfg.name, index, kept);
            return Err("취소됨".to_string());
        }
        let texts: Vec<String> = group
            .iter()
            .map(|&i| index.chunks[i].text.clone())
            .collect();
        let vecs = match embedder.embed(&texts) {
            Ok(vecs) => vecs,
            Err(e) => {
                save_partial(&cfg.name, index, kept);
                return Err(e);
            }
        };
        for (&i, v) in group.iter().zip(vecs) {
            if index.dims == 0 {
                index.dims = v.len();
            }
            if v.len() != index.dims || v.is_empty() {
                return Err(format!(
                    "벡터 길이가 다릅니다 ({} ≠ {}). 모델을 바꿨다면 색인을 지우고 다시 만드세요",
                    v.len(),
                    index.dims
                ));
            }
            kept[i] = Some(normalized(v));
        }
        progress(((done + 1) * BATCH).min(total), total);
    }
    index.vectors = kept
        .into_iter()
        .flat_map(|v| v.unwrap_or_default())
        .collect();
    if index.vectors.len() != index.chunks.len() * index.dims {
        return Err("색인을 만들지 못했습니다 (벡터 수가 맞지 않음)".to_string());
    }
    save(&cfg.name, &index)?;
    Ok(index)
}

/// What a build that stopped (cancelled, a failed batch) had finished: the files whose
/// chunks all have vectors, saved as the index so the next build embeds only the rest.
/// Thrown away, every embedding already paid for was paid again.
fn save_partial(name: &str, index: Index, kept: Vec<Option<Vec<f32>>>) {
    if index.dims == 0 {
        return;
    }
    let mut missing = vec![false; index.files.len()];
    for (c, v) in index.chunks.iter().zip(&kept) {
        if v.is_none() {
            missing[c.file] = true;
        }
    }
    let mut place = vec![None; index.files.len()];
    let mut out = Index {
        files: Vec::new(),
        chunks: Vec::new(),
        vectors: Vec::new(),
        ..index.clone_meta()
    };
    for (i, f) in index.files.into_iter().enumerate() {
        if !missing[i] {
            place[i] = Some(out.files.len());
            out.files.push(f);
        }
    }
    for (c, v) in index.chunks.into_iter().zip(kept) {
        if let (Some(file), Some(v)) = (place[c.file], v) {
            out.chunks.push(Chunk { file, ..c });
            out.vectors.extend(v);
        }
    }
    let _ = save(name, &out);
}

impl Index {
    /// Everything but the files, chunks and vectors.
    fn clone_meta(&self) -> Index {
        Index {
            version: self.version,
            provider: self.provider,
            model: self.model.clone(),
            chunk_chars: self.chunk_chars,
            dims: self.dims,
            built: self.built,
            skipped: self.skipped.clone(),
            ..Index::default()
        }
    }
}

// ── Searching ───────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub score: f32,
    pub path: String,
    pub lines: (u32, u32),
    pub text: String,
}

/// Lowercase words of two or more characters.
fn words(text: &str) -> Vec<String> {
    let mut w: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect();
    w.sort();
    w.dedup();
    w
}

/// The best `k` chunks for a query whose vector is `query_vec`.
pub fn search(index: &Index, query: &str, query_vec: &[f32], k: usize) -> Vec<Hit> {
    let q = normalized(query_vec.to_vec());
    let terms = words(query);
    let mut scored: Vec<(f32, usize)> = (0..index.chunks.len())
        .map(|i| {
            let meaning: f32 = if q.len() == index.dims {
                index.vector(i).iter().zip(&q).map(|(a, b)| a * b).sum()
            } else {
                0.0
            };
            let lower = index.chunks[i].text.to_lowercase();
            let word = if terms.is_empty() {
                0.0
            } else {
                terms.iter().filter(|t| lower.contains(t.as_str())).count() as f32
                    / terms.len() as f32
            };
            ((1.0 - WORD_WEIGHT) * meaning + WORD_WEIGHT * word, i)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored
        .into_iter()
        .take(k.max(1))
        .map(|(score, i)| {
            let c = &index.chunks[i];
            Hit {
                score,
                path: index.files[c.file].path.clone(),
                lines: c.lines,
                text: c.text.clone(),
            }
        })
        .collect()
}

/// Hits as numbered sources: `[n] file · lines a–b · score`, then the text.
pub fn format_hits(hits: &[Hit]) -> String {
    hits.iter()
        .enumerate()
        .map(|(i, h)| {
            format!(
                "[{}] {} · {}–{}줄 · {:.2}\n{}",
                i + 1,
                crate::attach::file_name(&h.path),
                h.lines.0,
                h.lines.1,
                h.score,
                h.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The loaded indexes, by base: (the files' modified times, the index). A query read and
/// parsed the whole index (often 100 MB) every time; an agent asks several times a run.
/// Two at most, as an index can be large.
static LOADED: std::sync::LazyLock<std::sync::Mutex<Vec<Loaded>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

/// A base's name, its two files' modified times, and the index read from them.
type Loaded = (
    String,
    (std::time::SystemTime, std::time::SystemTime),
    std::sync::Arc<Index>,
);

/// Drops the kept copy of a base, after it was written again.
fn forget_loaded(name: &str) {
    if let Ok(mut kept) = LOADED.lock() {
        kept.retain(|(n, _, _)| n != name);
    }
}

/// `load`, kept while its files stay the same.
pub fn load_shared(name: &str) -> Result<std::sync::Arc<Index>, String> {
    let path = index_path(name).ok_or("저장 위치를 알 수 없습니다")?;
    let stamp = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let stamps = stamp(&path).zip(stamp(&path.with_extension("vec")));
    if let (Some(now), Ok(kept)) = (stamps, LOADED.lock())
        && let Some((_, _, index)) = kept.iter().find(|(n, s, _)| n == name && *s == now)
    {
        return Ok(index.clone());
    }
    let index = std::sync::Arc::new(load(name)?);
    if let (Some(now), Ok(mut kept)) = (stamps, LOADED.lock()) {
        kept.retain(|(n, _, _)| n != name);
        kept.insert(0, (name.to_string(), now, index.clone()));
        kept.truncate(2);
    }
    Ok(index)
}

/// Loads the base, embeds the query and returns its best chunks as numbered sources.
pub fn query(name: &str, embedder: &dyn Embedder, text: &str, k: usize) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("검색할 글이 비어 있습니다".to_string());
    }
    let index = load_shared(name)?;
    if index.chunks.is_empty() {
        return Err(format!("지식 묶음 '{name}'에 읽은 글이 없습니다"));
    }
    // Vectors of another model (the settings changed, the index was not built again) give
    // meaningless scores, or none at all when the sizes differ: say so instead.
    if let Some((provider, model)) = embedder.space()
        && (index.provider != Some(provider) || index.model != model)
    {
        return Err(format!(
            "지식 묶음 '{name}'의 색인은 다른 임베딩 모델({})로 만들어졌습니다. 설정에서 색인을 다시 만드세요",
            index.model
        ));
    }
    let v = embedder
        .embed(&[text.to_string()])?
        .pop()
        .ok_or("임베딩 응답이 비어 있습니다")?;
    let hits = search(&index, text, &v, k);
    Ok(format_hits(&hits))
}

/// The `search_knowledge` tool of an agent: one named base, on top of its other tools.
pub struct KnowledgeTools<'a> {
    pub inner: &'a dyn crate::agent::ToolBackend,
    pub base: String,
    pub embedder: Box<dyn Embedder>,
}

/// The pseudo server of the knowledge tool.
pub const KNOWLEDGE_SERVER: &str = "knowledge";

impl crate::agent::ToolBackend for KnowledgeTools<'_> {
    fn catalog(&self) -> Vec<crate::agent::AgentTool> {
        let mut tools = self.inner.catalog();
        tools.push(crate::agent::AgentTool {
            server: KNOWLEDGE_SERVER.to_string(),
            name: "search_knowledge".to_string(),
            description: format!(
                "Searches the person's documents in the knowledge base '{}' and returns the \
                 best passages as numbered sources with file names and lines. Cite them.",
                self.base
            ),
            schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "What to look for"},
                    "k": {"type": "integer", "description": "Passages to return (1-10)"},
                },
                "required": ["query"],
            }),
        });
        tools
    }

    fn call(
        &self,
        server: &str,
        tool: &str,
        args: serde_json::Value,
        timeout: Duration,
    ) -> Result<String, String> {
        if tool != "search_knowledge" || !(server.is_empty() || server == KNOWLEDGE_SERVER) {
            return self.inner.call(server, tool, args, timeout);
        }
        let q = args["query"].as_str().unwrap_or("");
        let k = args["k"].as_u64().unwrap_or(5).clamp(1, 10) as usize;
        query(&self.base, &*self.embedder, q, k)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Vectors from the words a text holds: texts sharing words point the same way.
    pub(crate) struct WordEmbedder;

    impl Embedder for WordEmbedder {
        fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
            Ok(texts
                .iter()
                .map(|t| {
                    let mut v = vec![0.0f32; 64];
                    for w in words(t) {
                        let h = w
                            .bytes()
                            .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
                        v[(h % 64) as usize] += 1.0;
                    }
                    v
                })
                .collect())
        }
    }

    pub(crate) fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "symphony-kb-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn chunks_end_at_lines_and_keep_their_numbers() {
        let text = (1..=10)
            .map(|i| format!("line {i} {}", "x".repeat(90)))
            .collect::<Vec<_>>()
            .join("\n");
        let chunks = chunk_text(&text, 300);
        assert!(chunks.len() >= 3);
        assert_eq!(chunks[0].0.0, 1);
        for w in chunks.windows(2) {
            assert_eq!(w[1].0.0, w[0].0.1 + 1, "no line lost or repeated");
        }
        assert_eq!(chunks.last().unwrap().0.1, 10);
        let long = "가".repeat(700);
        let parts = chunk_text(&long, 300);
        assert_eq!(parts.len(), 3, "a long line is cut on its own");
        assert!(parts.iter().all(|(l, _)| *l == (1, 1)));
    }

    /// Building reads the folders (PDFs with text too, not hidden folders), embeds every chunk once,
    /// and a rebuild embeds only the changed file; the search finds by meaning and words.
    #[test]
    fn builds_incrementally_and_finds_the_right_passage() {
        struct Counting(std::sync::Mutex<usize>);
        impl Embedder for Counting {
            fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
                *self.0.lock().unwrap() += texts.len();
                WordEmbedder.embed(texts)
            }
        }
        let dir = temp_dir("build");
        std::fs::write(
            dir.join("계약.md"),
            "ACME 계약 금액은 3억 원이다\n납기는 12월",
        )
        .unwrap();
        std::fs::write(dir.join("회의.txt"), "다음 회의는 화요일 오후 세 시").unwrap();
        std::fs::write(dir.join("스캔.pdf"), b"%PDF-1.7").unwrap();
        std::fs::write(
            dir.join("견적.pdf"),
            crate::pdftext::tests::tiny_pdf("Quote ZETA 42 delivered by courier"),
        )
        .unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/notes.md"), "secret").unwrap();
        let mut cfg = KbConfig::new(&format!("t{}", std::process::id()));
        cfg.folders = vec![dir.display().to_string()];
        let emb = Counting(std::sync::Mutex::new(0));
        let none = AtomicBool::new(false);
        let p = plan(&cfg, None);
        // The damaged PDF (no text to find) is skipped, the one with text is read.
        assert_eq!(
            (p.files, p.changed, p.chunks, p.skipped),
            (4, 3, 3, 1),
            "{p:?}"
        );
        let mut listed = cfg.clone();
        listed.exts = "md, txt".to_string();
        assert_eq!(plan(&listed, None).files, 2);
        let index = build(&cfg, &emb, &none, &|_, _| {}).unwrap();
        assert_eq!(index.files.len(), 3);
        assert_eq!(index.skipped.len(), 1, "{:?}", index.skipped);
        assert_eq!(*emb.0.lock().unwrap(), 3);
        let hits = query(&cfg.name, &WordEmbedder, "ZETA courier", 1).unwrap();
        assert!(hits.starts_with("[1] 견적.pdf"), "{hits}");
        let hits = query(&cfg.name, &WordEmbedder, "ACME 계약 금액", 1).unwrap();
        assert!(hits.starts_with("[1] 계약.md · 1–2줄"), "{hits}");
        // Unchanged: nothing embedded again. Changed: only that file.
        build(&cfg, &emb, &none, &|_, _| {}).unwrap();
        assert_eq!(*emb.0.lock().unwrap(), 3);
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(dir.join("회의.txt"), "회의가 수요일 오전 열 시로 바뀜").unwrap();
        assert_eq!(plan(&cfg, load(&cfg.name).ok().as_ref()).changed, 1);
        build(&cfg, &emb, &none, &|_, _| {}).unwrap();
        assert_eq!(*emb.0.lock().unwrap(), 4);
        let hits = query(&cfg.name, &WordEmbedder, "회의 수요일", 1).unwrap();
        assert!(hits.contains("수요일"), "{hits}");
        // Another model: vectors do not compare, so everything is embedded again.
        cfg.model = "other".to_string();
        build(&cfg, &emb, &none, &|_, _| {}).unwrap();
        assert_eq!(*emb.0.lock().unwrap(), 7);
        // A query by another model than the index's says so (its scores meant nothing).
        struct Named(String, Provider);
        impl Embedder for Named {
            fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
                WordEmbedder.embed(texts)
            }
            fn space(&self) -> Option<(Provider, String)> {
                Some((self.1, self.0.clone()))
            }
        }
        assert!(query(&cfg.name, &Named(cfg.model(), cfg.provider), "회의", 1).is_ok());
        let e = query(&cfg.name, &Named("third".into(), cfg.provider), "회의", 1).unwrap_err();
        assert!(e.contains("다시 만드세요"), "{e}");
        // Kept between queries while its files stay the same.
        let a = load_shared(&cfg.name).unwrap();
        let b = load_shared(&cfg.name).unwrap();
        assert!(std::sync::Arc::ptr_eq(&a, &b));
        let _ = std::fs::remove_dir_all(dir);
        if let Some(p) = index_path(&cfg.name) {
            let _ = std::fs::remove_file(p.with_extension("vec"));
            let _ = std::fs::remove_file(p);
        }
    }

    /// Built again in the same clock tick (the files' modified times as before, as on a
    /// coarse clock): the next query reads the new index, not the copy kept from before.
    /// It failed on a CI runner, where the rebuild with another model was still compared
    /// as the first one.
    #[test]
    fn a_base_built_again_in_the_same_tick_is_read_again() {
        let dir = temp_dir("tick");
        std::fs::write(dir.join("회의.txt"), "다음 회의는 화요일").unwrap();
        let mut cfg = KbConfig::new(&format!("tick{}", std::process::id()));
        cfg.folders = vec![dir.display().to_string()];
        let none = AtomicBool::new(false);
        build(&cfg, &WordEmbedder, &none, &|_, _| {}).unwrap();
        let first = load_shared(&cfg.name).unwrap();
        let path = index_path(&cfg.name).unwrap();
        let vecs = path.with_extension("vec");
        let modified = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap();
        let before = [
            (path.clone(), modified(&path)),
            (vecs.clone(), modified(&vecs)),
        ];
        cfg.model = "other".to_string();
        build(&cfg, &WordEmbedder, &none, &|_, _| {}).unwrap();
        for (p, t) in &before {
            std::fs::File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_modified(*t)
                .unwrap();
            assert_eq!(modified(p), *t);
        }
        let second = load_shared(&cfg.name).unwrap();
        assert_ne!(first.model, second.model);
        assert_eq!(second.model, cfg.model());
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_file(vecs);
        let _ = std::fs::remove_file(path);
    }

    /// Repro 2026-12-12 R5: a file past its limit is turned away by its size, before it
    /// is read (it was read whole for its hash, then refused), in the plan and the build.
    #[test]
    fn a_file_past_its_limit_is_skipped_unread() {
        let dir = temp_dir("huge");
        let huge = dir.join("큰.txt");
        std::fs::write(&huge, b"").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&huge)
            .unwrap()
            .set_len(crate::attach::max_bytes("큰.txt") + 1)
            .unwrap();
        std::fs::write(dir.join("작은.txt"), "작은 문서").unwrap();
        let err = read_file(&huge, 800).unwrap_err();
        assert!(err.contains("MB보다 큽니다"), "{err}");
        let mut cfg = KbConfig::new(&format!("huge{}", std::process::id()));
        cfg.folders = vec![dir.display().to_string()];
        let p = plan(&cfg, None);
        assert_eq!((p.files, p.changed, p.skipped), (2, 1, 1), "{p:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A build that fails part way keeps what it finished: the next one embeds only the
    /// rest (it used to pay for every chunk again).
    #[test]
    fn a_failed_build_keeps_the_files_it_finished() {
        struct FailSecond(std::sync::Mutex<usize>);
        impl Embedder for FailSecond {
            fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
                let mut calls = self.0.lock().unwrap();
                *calls += 1;
                if *calls == 2 {
                    return Err("429 한도".to_string());
                }
                WordEmbedder.embed(texts)
            }
        }
        struct Counting(std::sync::Mutex<usize>);
        impl Embedder for Counting {
            fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
                *self.0.lock().unwrap() += texts.len();
                WordEmbedder.embed(texts)
            }
        }
        let dir = temp_dir("partial");
        for i in 0..40 {
            std::fs::write(dir.join(format!("f{i:02}.txt")), format!("문서 {i}번 내용")).unwrap();
        }
        let mut cfg = KbConfig::new(&format!("partial{}", std::process::id()));
        cfg.folders = vec![dir.display().to_string()];
        let none = AtomicBool::new(false);
        let failing = FailSecond(std::sync::Mutex::new(0));
        assert!(build(&cfg, &failing, &none, &|_, _| {}).is_err());
        let partial = load(&cfg.name).unwrap();
        assert_eq!(partial.files.len(), BATCH, "the first batch's files");
        let counting = Counting(std::sync::Mutex::new(0));
        let full = build(&cfg, &counting, &none, &|_, _| {}).unwrap();
        assert_eq!(full.files.len(), 40);
        assert_eq!(*counting.0.lock().unwrap(), 40 - BATCH, "only the rest");
        assert_eq!(full.chunks.len(), 40, "the kept files keep their chunks");
        assert_eq!(full.vectors.len(), 40 * full.dims);
        let hits = query(&cfg.name, &WordEmbedder, "문서 0번", 1).unwrap();
        assert!(hits.contains("f00.txt"), "{hits}");
        let _ = std::fs::remove_dir_all(dir);
        if let Some(p) = index_path(&cfg.name) {
            let _ = std::fs::remove_file(p.with_extension("vec"));
            let _ = std::fs::remove_file(p);
        }
    }

    /// Names the file system cannot hold as they are no longer share one index file.
    #[test]
    fn names_that_clean_up_alike_keep_their_own_index() {
        let names = ["a b", "a.b", "a_b"];
        let paths: Vec<PathBuf> = names
            .iter()
            .filter_map(|n| index_paths(n))
            .map(|p| p.0)
            .collect();
        assert_eq!(paths.len(), 3);
        assert!(
            paths[0] != paths[1] && paths[1] != paths[2] && paths[0] != paths[2],
            "{paths:?}"
        );
        assert!(paths[2].ends_with("a_b.json"), "a safe name keeps its file");
    }

    #[test]
    fn words_help_where_meaning_is_close() {
        let index = Index {
            version: VERSION,
            dims: 2,
            files: vec![FileEntry {
                path: "a".into(),
                size: 0,
                modified: 0,
                sha: String::new(),
            }],
            chunks: vec![
                Chunk {
                    file: 0,
                    lines: (1, 1),
                    text: "일반적인 이야기".into(),
                },
                Chunk {
                    file: 0,
                    lines: (2, 2),
                    text: "모델 XR-17 사양".into(),
                },
            ],
            vectors: vec![1.0, 0.0, 0.9, 0.43],
            ..Index::default()
        };
        // The query's vector need not be unit length.
        let hits = search(&index, "XR-17", &[10.0, 0.0], 1);
        assert_eq!(hits[0].lines, (2, 2), "the code name wins");
    }

    #[test]
    fn embedding_urls_come_from_the_chat_endpoints() {
        let e = |p: Provider, endpoint: &str| HttpEmbedder {
            provider: p,
            endpoint: endpoint.to_string(),
            key: None,
            model: "m".to_string(),
            timeout: Duration::from_secs(1),
        };
        assert_eq!(
            e(Provider::Local, "http://127.0.0.1:11434/api/chat")
                .url()
                .unwrap(),
            "http://127.0.0.1:11434/api/embed"
        );
        assert_eq!(
            e(Provider::OpenAi, "https://api.openai.com/v1/responses")
                .url()
                .unwrap(),
            "https://api.openai.com/v1/embeddings"
        );
        assert_eq!(
            e(
                Provider::Gemini,
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
            )
            .url()
            .unwrap(),
            "https://generativelanguage.googleapis.com/v1beta/models/m:batchEmbedContents"
        );
        assert!(e(Provider::Claude, "").url().is_err());
    }
}

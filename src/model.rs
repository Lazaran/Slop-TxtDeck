//! Everything that has nothing to do with drawing: finding files, reading them,
//! parsing `[[links]]`, resolving them, and the small metadata store (tags + category).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

/// Name of the hidden metadata file kept in the root folder.
pub const STORE_FILE: &str = ".txtdeck.json";
/// How much of each file is read for search, previews and links.
pub const READ_LIMIT: usize = 256 * 1024;
/// Default category colors (malachite, teal, blue, pink, amber, violet, orange, sky).
pub const CAT_PALETTE: [u32; 8] = [0x0bda51, 0x5fd1c0, 0x8db4ff, 0xf29cc0, 0xffb454, 0xb89cff, 0xff9b73, 0x6fd3f5];

const BINARY_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "ico", "tif", "tiff", "psd", "svg", "heic", "mp3", "wav", "flac",
    "ogg", "m4a", "aac", "mp4", "mkv", "avi", "mov", "wmv", "webm", "zip", "rar", "7z", "gz", "tar", "bz2", "xz",
    "iso", "exe", "dll", "msi", "bin", "dat", "db", "sqlite", "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx",
    "odt", "ods", "epub", "ttf", "otf", "woff", "woff2", "class", "jar", "pyc", "obj", "o", "lib", "so", "lnk",
    "tmp", "bak", "swp",
];

const SKIP_DIRS: &[&str] = &["$RECYCLE.BIN", "System Volume Information", "node_modules", "target", "__pycache__"];

// ---------------------------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct FileRec {
    /// Display path, always with `/` separators: relative to the main folder, or `<label>/...`
    /// for a connected extra folder. Unique, and the sort key of the file list.
    pub rel: String,
    /// Full path on disk.
    pub abs: PathBuf,
    /// Key in the metadata store: `rel` for the main folder, the absolute path for extra folders.
    pub key: String,
    /// Creation time (unix seconds), falls back to the modified time.
    pub created: i64,
    /// `Trip planning.txt`
    pub name: String,
    /// `Trip planning`
    pub stem: String,
    /// `.txt` (with dot) or empty.
    pub ext: String,
    /// Immediate parent folder relative to the root (`""` for files in the root).
    pub folder: String,
    pub size: u64,
    /// Unix seconds.
    pub mtime: i64,
    /// First few lines flattened to one line, for cards.
    pub preview: String,
    /// First ~1500 characters, for the detail panel.
    pub head: String,
    /// Lowercased content used for search.
    pub lower: String,
    /// Link targets exactly as written between `[[` and `]]`.
    pub links: Vec<String>,
    /// False until the content has been read (names show up first, content a moment later).
    pub loaded: bool,
}

#[derive(Clone, Debug)]
pub struct Walked {
    pub rel: String,
    pub abs: PathBuf,
    pub key: String,
    pub size: u64,
    pub mtime: i64,
    pub created: i64,
}

/// A connected folder. The first (`primary`) one holds the metadata file.
#[derive(Clone, Debug, PartialEq)]
pub struct Mount {
    pub label: String,
    pub path: PathBuf,
    pub primary: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Mounts(pub Vec<Mount>);

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

impl Mounts {
    /// `primary` plus extra folders. Extra folders get their folder name as label (made unique).
    pub fn new(primary: &Path, extras: &[PathBuf]) -> Mounts {
        let mut v = vec![Mount { label: String::new(), path: primary.to_path_buf(), primary: true }];
        for e in extras {
            if e == primary || v.iter().any(|m| &m.path == e) {
                continue;
            }
            let base = e.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| slash(e));
            let mut label = base.clone();
            let mut n = 2;
            while v.iter().any(|m| m.label.eq_ignore_ascii_case(&label)) || primary.join(&label).exists() {
                label = format!("{base} ({n})");
                n += 1;
            }
            v.push(Mount { label, path: e.clone(), primary: false });
        }
        Mounts(v)
    }

    pub fn primary(&self) -> &Mount {
        &self.0[0]
    }

    /// Which mount holds this absolute path (the deepest match wins).
    pub fn mount_of(&self, abs: &Path) -> Option<&Mount> {
        self.0.iter().filter(|m| abs.starts_with(&m.path)).max_by_key(|m| m.path.components().count())
    }

    /// Display path for an absolute path.
    pub fn rel_of(&self, abs: &Path) -> Option<String> {
        let m = self.mount_of(abs)?;
        let inner = slash(abs.strip_prefix(&m.path).ok()?);
        Some(match (m.primary, inner.is_empty()) {
            (true, _) => inner,
            (false, true) => m.label.clone(),
            (false, false) => format!("{}/{}", m.label, inner),
        })
    }

    pub fn key_of(&self, abs: &Path) -> Option<String> {
        let m = self.mount_of(abs)?;
        Some(if m.primary { slash(abs.strip_prefix(&m.path).ok()?) } else { slash(abs) })
    }

    /// Absolute path for a display path (a folder or a file).
    pub fn abs_of(&self, rel: &str) -> PathBuf {
        let first = rel.split('/').next().unwrap_or("");
        if let Some(m) = self.0.iter().skip(1).find(|m| !first.is_empty() && m.label == first) {
            let rest = rel[first.len()..].trim_start_matches('/');
            return if rest.is_empty() { m.path.clone() } else { m.path.join(rest) };
        }
        if rel.is_empty() { self.primary().path.clone() } else { self.primary().path.join(rel) }
    }

    /// Is this display path the base of a connected folder (the root or an extra one)?
    pub fn is_base(&self, rel: &str) -> bool {
        rel.is_empty() || self.0.iter().skip(1).any(|m| m.label == rel)
    }
}

fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

pub fn ext_of(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name[i..].to_string(),
        _ => String::new(),
    }
}

fn secs(t: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64)
}

/// Walk one connected folder: candidate text files (cheap: metadata only) and every folder in it.
pub fn walk(m: &Mount) -> (Vec<Walked>, Vec<String>) {
    let mut out = Vec::new();
    let mut dirs = Vec::new();
    let prefix = if m.primary { String::new() } else { m.label.clone() };
    if !m.primary {
        dirs.push(m.label.clone());
    }
    let mut stack: Vec<(PathBuf, String)> = vec![(m.path.clone(), prefix)];
    while let Some((dir, rel_dir)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if is_hidden(&name) {
                continue;
            }
            let Ok(ft) = entry.file_type() else { continue };
            let rel = if rel_dir.is_empty() { name.clone() } else { format!("{rel_dir}/{name}") };
            if ft.is_dir() {
                if SKIP_DIRS.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
                    continue;
                }
                dirs.push(rel.clone());
                stack.push((entry.path(), rel));
            } else if ft.is_file() {
                let ext = ext_of(&name).trim_start_matches('.').to_ascii_lowercase();
                if BINARY_EXTS.contains(&ext.as_str()) {
                    continue;
                }
                let Ok(md) = entry.metadata() else { continue };
                let mtime = secs(md.modified()).unwrap_or(0);
                let created = secs(md.created()).unwrap_or(mtime);
                let abs = entry.path();
                let key = if m.primary { rel.clone() } else { slash(&abs) };
                out.push(Walked { rel, abs, key, size: md.len(), mtime, created });
            }
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    dirs.sort();
    (out, dirs)
}

/// A placeholder record (name known, content not read yet).
pub fn placeholder(w: &Walked) -> FileRec {
    let name = w.rel.rsplit('/').next().unwrap_or(&w.rel).to_string();
    let ext = ext_of(&name);
    let stem = name[..name.len() - ext.len()].to_string();
    let folder = match w.rel.rfind('/') {
        Some(i) => w.rel[..i].to_string(),
        None => String::new(),
    };
    FileRec {
        rel: w.rel.clone(),
        abs: w.abs.clone(),
        key: w.key.clone(),
        created: w.created,
        name,
        stem,
        ext,
        folder,
        size: w.size,
        mtime: w.mtime,
        ..Default::default()
    }
}

/// Decode bytes as text if they look like text; `None` means "binary, skip it".
pub fn decode_text(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let le = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let sample = &bytes[..bytes.len().min(8192)];
    if sample.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(bytes).into_owned())
}

/// Read the content of one file and fill in the derived fields. `None` = not a text file.
pub fn load(w: &Walked) -> Option<FileRec> {
    let mut rec = placeholder(w);
    let mut buf = Vec::new();
    let f = fs::File::open(&w.abs).ok()?;
    f.take(READ_LIMIT as u64).read_to_end(&mut buf).ok()?;
    let text = decode_text(&buf)?;
    fill(&mut rec, &text);
    Some(rec)
}

pub fn fill(rec: &mut FileRec, text: &str) {
    rec.links = parse_links(text);
    rec.lower = text.to_lowercase();
    rec.head = text.chars().take(1500).collect::<String>().replace('\r', "");
    let mut preview = String::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()).take(4) {
        if !preview.is_empty() {
            preview.push(' ');
        }
        preview.push_str(line);
        if preview.chars().count() > 260 {
            break;
        }
    }
    rec.preview = preview.chars().take(260).collect();
    rec.loaded = true;
}

// ---------------------------------------------------------------------------------------------
// Links
// ---------------------------------------------------------------------------------------------

/// Find every `[[target]]`, `[[target|alias]]` or `[[target#heading]]` and return the targets.
pub fn parse_links(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let inner = &after[..end];
        if !inner.contains('\n') && !inner.contains('[') && !inner.contains(']') && inner.len() < 200 {
            let target = inner.split(['|', '#']).next().unwrap_or("").trim();
            if !target.is_empty() && !out.iter().any(|t| t == target) {
                out.push(target.to_string());
            }
            rest = &after[end + 2..];
        } else {
            rest = &rest[start + 2..];
        }
    }
    out
}

/// Rewrite the targets of `[[target]]`, `[[target|alias]]` and `[[target#heading]]` links.
/// `f` gets each target and returns its replacement (or None to leave it). None back when nothing changed.
pub fn rewrite_links(text: &str, f: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    let mut changed = false;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let inner = &after[..end];
        if !inner.contains('\n') && !inner.contains('[') && !inner.contains(']') && inner.len() < 200 {
            let cut = inner.find(['|', '#']).unwrap_or(inner.len());
            let (target, suffix) = inner.split_at(cut);
            let trimmed = target.trim();
            out.push_str(&rest[..start + 2]);
            match (!trimmed.is_empty()).then(|| f(trimmed)).flatten() {
                Some(new) => {
                    let lead = &target[..target.len() - target.trim_start().len()];
                    let trail = &target[target.trim_end().len()..];
                    out.push_str(lead);
                    out.push_str(&new);
                    out.push_str(trail);
                    changed = true;
                }
                None => out.push_str(target),
            }
            out.push_str(suffix);
            out.push_str("]]");
            rest = &after[end + 2..];
        } else {
            out.push_str(&rest[..start + 2]);
            rest = &rest[start + 2..];
        }
    }
    out.push_str(rest);
    changed.then_some(out)
}

pub fn norm_link(s: &str) -> String {
    norm(s)
}

fn norm(s: &str) -> String {
    s.replace('\\', "/").trim().to_lowercase()
}

/// The link graph over a sorted list of files.
#[derive(Default, Debug)]
pub struct Graph {
    /// For each file: resolved outgoing links (file indices), no duplicates, no self links.
    pub out: Vec<Vec<usize>>,
    /// For each file: link targets that match no file.
    pub broken: Vec<Vec<String>>,
    /// For each file: files that link to it.
    pub inn: Vec<Vec<usize>>,
}

impl Graph {
    pub fn build(files: &[Arc<FileRec>]) -> Graph {
        let n = files.len();
        // Shallow files win when two files share a name.
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&i| (files[i].rel.matches('/').count(), files[i].rel.clone()));
        let mut by_rel: HashMap<String, usize> = HashMap::new();
        let mut by_name: HashMap<String, usize> = HashMap::new();
        let mut by_stem: HashMap<String, usize> = HashMap::new();
        for &i in &order {
            let f = &files[i];
            let relno = norm(&f.rel[..f.rel.len() - f.ext.len()]);
            by_rel.entry(relno).or_insert(i);
            by_name.entry(norm(&f.name)).or_insert(i);
            by_stem.entry(norm(&f.stem)).or_insert(i);
        }
        let mut g = Graph { out: vec![vec![]; n], broken: vec![vec![]; n], inn: vec![vec![]; n] };
        for (i, f) in files.iter().enumerate() {
            for t in &f.links {
                let k = norm(t);
                let hit = by_rel.get(&k).or_else(|| by_name.get(&k)).or_else(|| by_stem.get(&k)).copied();
                match hit {
                    Some(j) if j != i => {
                        if !g.out[i].contains(&j) {
                            g.out[i].push(j);
                            g.inn[j].push(i);
                        }
                    }
                    Some(_) => {}
                    None => g.broken[i].push(t.clone()),
                }
            }
        }
        g
    }

    pub fn link_count(&self) -> usize {
        self.out.iter().map(Vec::len).sum()
    }
    pub fn broken_count(&self) -> usize {
        self.broken.iter().map(Vec::len).sum()
    }
}

// ---------------------------------------------------------------------------------------------
// Metadata store (tags + categories), one hidden JSON file in the root folder
// ---------------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Meta {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub tags: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// (size, mtime) last time we saw the file: lets us follow a rename done outside the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sig: Option<(u64, i64)>,
}

impl Meta {
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty() && self.category.is_none()
    }
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Store {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub files: BTreeMap<String, Meta>,
    /// Custom colors (0xRRGGBB). Keys: `cat:<path>`, `tag:<name>`, `file:<key>`, `link:<from key>><to key>`, `folder:<rel>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, u32>,
}

impl Store {
    pub fn load(root: &Path) -> Store {
        fs::read(root.join(STORE_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<Store>(&b).ok())
            .unwrap_or_else(|| Store { version: 1, ..Default::default() })
    }

    pub fn save(&self, root: &Path) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        write_hidden(&root.join(STORE_FILE), &json)
    }

    pub fn meta(&self, rel: &str) -> Option<&Meta> {
        self.files.get(rel)
    }

    pub fn meta_mut(&mut self, rel: &str) -> &mut Meta {
        self.files.entry(rel.to_string()).or_default()
    }

    pub fn add_tag(&mut self, rel: &str, tag: &str) -> bool {
        let tag = clean_tag(tag);
        if tag.is_empty() {
            return false;
        }
        self.meta_mut(rel).tags.insert(tag)
    }

    pub fn remove_tag(&mut self, rel: &str, tag: &str) {
        if let Some(m) = self.files.get_mut(rel) {
            m.tags.remove(tag);
        }
        self.prune_empty();
    }

    /// Rename a tag everywhere; naming it after a tag that already exists merges the two.
    pub fn rename_tag(&mut self, from: &str, to: &str) {
        let to = clean_tag(to);
        if to.is_empty() || to == from {
            return;
        }
        for m in self.files.values_mut() {
            if m.tags.remove(from) {
                m.tags.insert(to.clone());
            }
        }
        if let Some(c) = self.colors.remove(&format!("tag:{from}")) {
            self.colors.entry(format!("tag:{to}")).or_insert(c);
        }
    }

    /// Take a tag off every file.
    pub fn delete_tag(&mut self, tag: &str) {
        for m in self.files.values_mut() {
            m.tags.remove(tag);
        }
        self.colors.remove(&format!("tag:{tag}"));
        self.prune_empty();
    }

    /// Remove a category: its files become uncategorized and its sub-categories move up one level.
    pub fn delete_category(&mut self, path: &str) {
        let parent = path.rsplit_once('/').map(|x| x.0).unwrap_or("").to_string();
        let map = |c: &str| -> Option<String> {
            let rest = c.strip_prefix(&format!("{path}/"))?;
            Some(if parent.is_empty() { rest.to_string() } else { format!("{parent}/{rest}") })
        };
        let old: Vec<String> = self.categories.clone();
        for c in &old {
            if let Some(n) = map(c) {
                self.add_category(&n);
            }
        }
        self.categories.retain(|c| c != path && map(c).is_none());
        for m in self.files.values_mut() {
            match m.category.as_deref() {
                Some(c) if c == path => m.category = None,
                Some(c) => {
                    if let Some(n) = map(c) {
                        m.category = Some(n);
                    }
                }
                None => {}
            }
        }
        let moved: Vec<(String, u32)> = self.colors.iter().filter_map(|(k, v)| k.strip_prefix("cat:").and_then(map).map(|n| (format!("cat:{n}"), *v))).collect();
        self.colors.retain(|k, _| !k.strip_prefix("cat:").is_some_and(|c| c == path || map(c).is_some()));
        self.colors.extend(moved);
        self.prune_empty();
    }

    pub fn set_category(&mut self, rel: &str, cat: Option<String>) {
        if let Some(c) = &cat {
            self.add_category(c);
        }
        self.meta_mut(rel).category = cat;
        self.prune_empty();
    }

    /// Add a category such as `Work` or `Work/Reports` (its parents are added too).
    pub fn add_category(&mut self, path: &str) -> String {
        let clean: Vec<&str> = path.split('/').map(str::trim).filter(|p| !p.is_empty()).collect();
        let mut acc = String::new();
        for part in clean {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            if !self.categories.contains(&acc) {
                self.categories.push(acc.clone());
            }
        }
        acc
    }

    /// Move a category (and everything under it) to a new path. Files, colors and sub-categories follow.
    pub fn rename_category(&mut self, from: &str, to: &str) {
        let to = self.add_category(to);
        if to.is_empty() || to == from {
            return;
        }
        let map = |c: &str| -> Option<String> {
            if c == from {
                Some(to.clone())
            } else {
                c.strip_prefix(&format!("{from}/")).map(|rest| format!("{to}/{rest}"))
            }
        };
        let old: Vec<String> = self.categories.clone();
        for c in old {
            if let Some(n) = map(&c) {
                self.add_category(&n);
            }
        }
        self.categories.retain(|c| map(c).is_none());
        for m in self.files.values_mut() {
            if let Some(n) = m.category.as_deref().and_then(map) {
                m.category = Some(n);
            }
        }
        let moved: Vec<(String, u32)> = self
            .colors
            .iter()
            .filter_map(|(k, v)| k.strip_prefix("cat:").and_then(map).map(|n| (format!("cat:{n}"), *v)))
            .collect();
        self.colors.retain(|k, _| !k.strip_prefix("cat:").is_some_and(|c| map(c).is_some()));
        self.colors.extend(moved);
    }

    /// Every category path including parents, sorted so that children follow their parent.
    pub fn category_paths(&self) -> Vec<String> {
        let mut all: BTreeSet<String> = BTreeSet::new();
        for c in &self.categories {
            let mut acc = String::new();
            for part in c.split('/') {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(part);
                all.insert(acc.clone());
            }
        }
        all.into_iter().collect()
    }

    pub fn color(&self, key: &str) -> Option<u32> {
        self.colors.get(key).copied()
    }

    pub fn set_color(&mut self, key: &str, c: Option<u32>) {
        match c {
            Some(c) => {
                self.colors.insert(key.to_string(), c);
            }
            None => {
                self.colors.remove(key);
            }
        }
    }

    /// A file or folder moved on disk: carry its metadata and colors to the new key.
    pub fn rekey(&mut self, old: &str, new: &str) {
        let map = |k: &str| -> Option<String> {
            if k == old {
                Some(new.to_string())
            } else {
                k.strip_prefix(&format!("{old}/")).map(|rest| format!("{new}/{rest}"))
            }
        };
        let moved: Vec<(String, String)> = self.files.keys().filter_map(|k| map(k).map(|n| (k.clone(), n))).collect();
        for (o, n) in moved {
            if let Some(m) = self.files.remove(&o) {
                self.files.insert(n, m);
            }
        }
        let mut changed: Vec<(String, String, u32)> = Vec::new();
        for (k, v) in &self.colors {
            if let Some(r) = k.strip_prefix("file:") {
                if let Some(n) = map(r) {
                    changed.push((k.clone(), format!("file:{n}"), *v));
                }
            } else if let Some(r) = k.strip_prefix("link:") {
                if let Some((a, b)) = r.split_once('>') {
                    let (na, nb) = (map(a), map(b));
                    if na.is_some() || nb.is_some() {
                        changed.push((k.clone(), format!("link:{}>{}", na.unwrap_or(a.into()), nb.unwrap_or(b.into())), *v));
                    }
                }
            }
        }
        for (o, n, v) in changed {
            self.colors.remove(&o);
            self.colors.insert(n, v);
        }
    }

    /// A folder moved: its `folder:` colors (keyed by display path) follow it.
    pub fn rekey_folder(&mut self, old: &str, new: &str) {
        let moved: Vec<(String, String, u32)> = self
            .colors
            .iter()
            .filter_map(|(k, v)| {
                let r = k.strip_prefix("folder:")?;
                let n = if r == old { new.to_string() } else { format!("{new}/{}", r.strip_prefix(&format!("{old}/"))?) };
                Some((k.clone(), format!("folder:{n}"), *v))
            })
            .collect();
        for (o, n, v) in moved {
            self.colors.remove(&o);
            self.colors.insert(n, v);
        }
    }

    /// Forget everything about a file that no longer exists.
    pub fn forget(&mut self, key: &str) {
        self.files.remove(key);
        self.colors.retain(|k, _| {
            let r = k.strip_prefix("file:").or_else(|| k.strip_prefix("link:"));
            !r.is_some_and(|r| r.split('>').any(|p| p == key))
        });
    }

    pub fn prune_empty(&mut self) {
        self.files.retain(|_, m| !m.is_empty());
    }

    /// Keep the store in step with the files on disk. Returns true if anything changed.
    /// A file that vanished and a new file with identical (size, mtime) are treated as a rename.
    pub fn reconcile(&mut self, files: &[Arc<FileRec>]) -> bool {
        let mut changed = false;
        let present: BTreeSet<&str> = files.iter().map(|f| f.key.as_str()).collect();
        let mut sig_to_new: HashMap<(u64, i64), Vec<&str>> = HashMap::new();
        for f in files {
            if !self.files.contains_key(&f.key) {
                sig_to_new.entry((f.size, f.mtime)).or_default().push(&f.key);
            }
        }
        let missing: Vec<String> = self
            .files
            .iter()
            .filter(|(k, m)| !present.contains(k.as_str()) && !m.is_empty())
            .map(|(k, _)| k.clone())
            .collect();
        for old in missing {
            let Some(sig) = self.files.get(&old).and_then(|m| m.sig) else { continue };
            if let Some(cands) = sig_to_new.get(&sig) {
                if cands.len() == 1 {
                    let new_rel = cands[0].to_string();
                    if let Some(m) = self.files.remove(&old) {
                        self.files.insert(new_rel, m);
                        changed = true;
                    }
                }
            }
        }
        // refresh signatures of files that carry metadata
        for f in files {
            if let Some(m) = self.files.get_mut(&f.key) {
                let sig = Some((f.size, f.mtime));
                if m.sig != sig {
                    m.sig = sig;
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn all_tags(&self) -> Vec<(String, usize)> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for m in self.files.values() {
            for t in &m.tags {
                *counts.entry(t).or_default() += 1;
            }
        }
        let mut v: Vec<(String, usize)> = counts.into_iter().map(|(k, c)| (k.to_string(), c)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }
}

pub fn clean_tag(t: &str) -> String {
    t.trim().trim_start_matches('#').trim().to_lowercase().replace(char::is_whitespace, "-")
}

/// Write a file and, on Windows, mark it Hidden (opening an already-hidden file for writing
/// only works if the Hidden attribute is passed again).
pub fn write_hidden(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.attributes(0x2); // FILE_ATTRIBUTE_HIDDEN
    }
    let mut f = opts.open(path)?;
    f.write_all(data)
}

// ---------------------------------------------------------------------------------------------
// Links written by the app: a `[[A]] [[B]]` line at the very top of a file
// ---------------------------------------------------------------------------------------------

/// Text between the link line and the content: two newlines.
pub const LINK_GAP: &str = "\n\n";

fn only_links(line: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = line.trim();
    if rest.is_empty() {
        return None;
    }
    while !rest.is_empty() {
        let inner = rest.strip_prefix("[[")?;
        let end = inner.find("]]")?;
        let body = &inner[..end];
        if body.contains(['[', ']']) || body.trim().is_empty() {
            return None;
        }
        out.push(body.to_string());
        rest = inner[end + 2..].trim_start();
    }
    Some(out)
}

/// If the file starts with a line that is nothing but `[[links]]`, return them and the text after
/// that line (leading blank lines removed).
pub fn split_link_block(text: &str) -> (Vec<String>, &str) {
    let first_end = text.find('\n').unwrap_or(text.len());
    match only_links(&text[..first_end]) {
        Some(links) => (links, text[first_end..].trim_start_matches(['\r', '\n'])),
        None => (Vec::new(), text),
    }
}

/// The text with its link block replaced by `links` (no block at all when `links` is empty).
pub fn with_link_block(text: &str, links: &[String]) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let (_, rest) = split_link_block(text);
    if links.is_empty() {
        return rest.to_string();
    }
    let line = links.iter().map(|l| format!("[[{l}]]")).collect::<Vec<_>>().join(" ");
    format!("{line}{}{rest}", LINK_GAP.replace('\n', nl))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Enc {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

/// Read a whole text file and remember how it was encoded, so it can be written back the same way.
pub fn read_text(path: &Path) -> std::io::Result<(String, Enc)> {
    let meta = fs::metadata(path)?;
    if meta.len() > 20 * 1024 * 1024 {
        return Err(std::io::Error::other("file is too large to edit"));
    }
    let bytes = fs::read(path)?;
    let enc = if bytes.starts_with(&[0xFF, 0xFE]) {
        Enc::Utf16Le
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        Enc::Utf16Be
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        Enc::Utf8Bom
    } else {
        Enc::Utf8
    };
    let text = decode_text(&bytes).ok_or_else(|| std::io::Error::other("not a text file"))?;
    Ok((text, enc))
}

pub fn write_text(path: &Path, text: &str, enc: Enc) -> std::io::Result<()> {
    let bytes: Vec<u8> = match enc {
        Enc::Utf8 => text.as_bytes().to_vec(),
        Enc::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
        Enc::Utf16Le => {
            let mut v = vec![0xFF, 0xFE];
            v.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
            v
        }
        Enc::Utf16Be => {
            let mut v = vec![0xFE, 0xFF];
            v.extend(text.encode_utf16().flat_map(|u| u.to_be_bytes()));
            v
        }
    };
    fs::write(path, bytes)
}

/// What to write between the brackets so the link finds exactly `target` from anywhere.
pub fn link_text_for(target: &FileRec, all: &[Arc<FileRec>]) -> String {
    let same_stem = all.iter().filter(|f| f.stem.eq_ignore_ascii_case(&target.stem)).count();
    if same_stem <= 1 {
        target.stem.clone()
    } else {
        target.rel[..target.rel.len() - target.ext.len()].to_string()
    }
}

// ---------------------------------------------------------------------------------------------
// Files on disk: create, move, recycle
// ---------------------------------------------------------------------------------------------

pub fn create_file(path: &Path) -> std::io::Result<()> {
    if path.exists() {
        return Err(std::io::Error::other("a file with that name already exists"));
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, b"")
}

pub fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        return Err(std::io::Error::other(format!("{} already exists there", to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())));
    }
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) if from.is_file() => {
            fs::copy(from, to)?;
            fs::remove_file(from)
        }
        Err(e) => Err(e),
    }
}

/// Send a file to the Recycle Bin (Windows). Elsewhere: the user's trash folder.
pub fn recycle(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let p = path.to_string_lossy().replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName Microsoft.VisualBasic; \
             [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{p}','OnlyErrorDialogs','SendToRecycleBin')"
        );
        let st = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", &script])
            .creation_flags(0x0800_0000)
            .status()?;
        if st.success() { Ok(()) } else { Err(std::io::Error::other("the Recycle Bin refused the file")) }
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let dir = home.join(".local/share/Trash/files");
        fs::create_dir_all(&dir)?;
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
        let mut to = dir.join(&name);
        let mut n = 1;
        while to.exists() {
            to = dir.join(format!("{name}.{n}"));
            n += 1;
        }
        move_path(path, &to)
    }
}

// ---------------------------------------------------------------------------------------------
// Undo / redo: a snapshot of the metadata, the files that an action touched and the moves it made
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Snap {
    pub label: String,
    pub store: Store,
    /// Files to put back exactly as they were (`None` = the file did not exist).
    pub files: Vec<(PathBuf, Option<Vec<u8>>)>,
    /// Renames to perform when this snapshot is applied: (from, to).
    pub moves: Vec<(PathBuf, PathBuf)>,
    /// Folders to make (`true`) or remove if empty (`false`) when this snapshot is applied.
    pub dirs: Vec<(PathBuf, bool)>,
}

impl Snap {
    pub fn capture(label: &str, store: &Store, paths: &[PathBuf]) -> Snap {
        let files = paths
            .iter()
            .map(|p| {
                let bytes = match fs::metadata(p) {
                    Ok(m) if m.is_file() && m.len() <= 20 * 1024 * 1024 => fs::read(p).ok(),
                    _ => None,
                };
                (p.clone(), bytes)
            })
            .collect();
        Snap { label: label.to_string(), store: store.clone(), files, moves: Vec::new(), dirs: Vec::new() }
    }

    /// Put things back as this snapshot says; returns the snapshot that undoes that again.
    pub fn apply(self, store: &mut Store) -> std::io::Result<Snap> {
        let mut inverse_moves = Vec::new();
        for (from, to) in &self.moves {
            move_path(from, to)?;
            inverse_moves.push((to.clone(), from.clone()));
        }
        inverse_moves.reverse();
        let mut inverse_dirs = Vec::new();
        for (dir, make) in &self.dirs {
            if *make {
                fs::create_dir_all(dir)?;
            } else {
                let _ = fs::remove_dir(dir);
            }
            inverse_dirs.push((dir.clone(), !*make));
        }
        let mut inverse_files = Vec::new();
        for (path, state) in &self.files {
            let now = fs::read(path).ok();
            inverse_files.push((path.clone(), now));
            match state {
                Some(bytes) => {
                    if let Some(dir) = path.parent() {
                        fs::create_dir_all(dir)?;
                    }
                    fs::write(path, bytes)?;
                }
                None => {
                    let _ = fs::remove_file(path);
                }
            }
        }
        let inverse = Snap { label: self.label.clone(), store: store.clone(), files: inverse_files, moves: inverse_moves, dirs: inverse_dirs };
        *store = self.store;
        Ok(inverse)
    }
}

// ---------------------------------------------------------------------------------------------
// Opening files
// ---------------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Editor {
    /// Whatever Windows has set for that file type (Notepad for .txt by default).
    #[default]
    System,
    Notepad,
}

/// Show a file in Explorer (Windows) or its folder elsewhere.
pub fn reveal(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe").arg(format!("/select,{}", path.display())).spawn().map(|_| ())
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn().map(|_| ())
    }
}

pub fn open_file(path: &Path, editor: Editor) -> std::io::Result<()> {
    use std::process::Command;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = match editor {
            Editor::Notepad => {
                let mut c = Command::new("notepad.exe");
                c.arg(path);
                c
            }
            Editor::System => {
                let mut c = Command::new("rundll32.exe");
                c.arg("url.dll,FileProtocolHandler").arg(path);
                c
            }
        };
        cmd.creation_flags(CREATE_NO_WINDOW).spawn().map(|_| ())
    }
    #[cfg(not(windows))]
    {
        let _ = editor;
        Command::new("xdg-open").arg(path).spawn().map(|_| ())
    }
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(rel: &str, text: &str) -> Arc<FileRec> {
        let mut r = placeholder(&Walked {
            rel: rel.into(),
            abs: PathBuf::from("/x").join(rel),
            key: rel.into(),
            size: text.len() as u64,
            mtime: 100,
            created: 50,
        });
        fill(&mut r, text);
        Arc::new(r)
    }

    #[test]
    fn rewrites_link_targets_and_keeps_the_rest() {
        let t = "[[Old]] and [[ Old |shown]] and [[old#Top]] and [[Other]] and [[a\nb]]";
        let r = rewrite_links(t, &mut |x| (x.eq_ignore_ascii_case("old")).then(|| "New name".to_string())).unwrap();
        assert_eq!(r, "[[New name]] and [[ New name |shown]] and [[New name#Top]] and [[Other]] and [[a\nb]]");
        assert!(rewrite_links("[[Other]]", &mut |_| None).is_none());
    }

    #[test]
    fn tags_and_categories_can_be_renamed_merged_and_deleted() {
        let mut s = Store::default();
        s.add_tag("a.txt", "red");
        s.add_tag("b.txt", "blue");
        s.add_tag("b.txt", "red");
        s.set_color("tag:red", Some(0xff0000));
        s.rename_tag("red", "blue");
        assert_eq!(s.meta("a.txt").unwrap().tags.iter().collect::<Vec<_>>(), vec!["blue"]);
        assert_eq!(s.meta("b.txt").unwrap().tags.len(), 1);
        assert_eq!(s.color("tag:blue"), Some(0xff0000));
        s.delete_tag("blue");
        assert!(s.meta("a.txt").is_none() && s.color("tag:blue").is_none());

        s.set_category("a.txt", Some("Work/Reports/Q1".into()));
        s.set_category("b.txt", Some("Work/Reports".into()));
        s.set_color("cat:Work/Reports/Q1", Some(0x00ff00));
        s.delete_category("Work/Reports");
        assert_eq!(s.meta("a.txt").unwrap().category.as_deref(), Some("Work/Q1"));
        assert!(s.meta("b.txt").is_none());
        assert_eq!(s.color("cat:Work/Q1"), Some(0x00ff00));
        assert!(!s.category_paths().iter().any(|c| c == "Work/Reports" || c == "Work/Reports/Q1"));
    }

    #[test]
    fn parses_links() {
        let l = parse_links("see [[Packing list]] and [[Budget 2027|the budget]], [[Notes#Top]] [[ ]] [[a\nb]] [[Packing list]]");
        assert_eq!(l, vec!["Packing list", "Budget 2027", "Notes"]);
        assert!(parse_links("no links [here] or [[unclosed").is_empty());
    }

    #[test]
    fn resolves_links_and_flags_broken() {
        let files = vec![
            rec("Projects/Trip planning.txt", "[[Packing list]] [[Budget 2027]] [[projects/trip planning]]"),
            rec("Projects/Packing list.txt", ""),
            rec("Budget 2027.md", "[[Taxes 2026]] [[Trip Planning.TXT]]"),
        ];
        let g = Graph::build(&files);
        assert_eq!(g.out[0], vec![1, 2]); // self-link ignored
        assert_eq!(g.broken[2], vec!["Taxes 2026".to_string()]);
        assert_eq!(g.out[2], vec![0]);
        assert_eq!(g.inn[0], vec![2]);
        assert_eq!(g.link_count(), 3);
        assert_eq!(g.broken_count(), 1);
    }

    #[test]
    fn shallow_file_wins_duplicate_names() {
        let files = vec![rec("a/Note.txt", ""), rec("Note.txt", ""), rec("x.txt", "[[note]]")];
        let g = Graph::build(&files);
        assert_eq!(g.out[2], vec![1]);
    }

    #[test]
    fn decodes_text_and_rejects_binary() {
        assert_eq!(decode_text(b"hello").unwrap(), "hello");
        assert!(decode_text(&[0x89, b'P', b'N', b'G', 0, 1, 2]).is_none());
        assert_eq!(decode_text(&[0xEF, 0xBB, 0xBF, b'h', b'i']).unwrap(), "hi");
        assert_eq!(decode_text(&[0xFF, 0xFE, b'h', 0, b'i', 0]).unwrap(), "hi");
    }

    #[test]
    fn preview_is_flattened() {
        let r = rec("a.txt", "\n  First line  \n\nSecond line\nThird\nFourth\nFifth");
        assert_eq!(r.preview, "First line Second line Third Fourth");
        assert!(r.loaded);
    }

    #[test]
    fn store_roundtrip_and_tags() {
        let dir = std::env::temp_dir().join(format!("txtdeck-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut s = Store::default();
        assert!(s.add_tag("a.txt", "#Travel Plans"));
        assert!(!s.add_tag("a.txt", "travel-plans"));
        s.set_category("a.txt", Some("Notes".into()));
        s.save(&dir).unwrap();
        s.save(&dir).unwrap(); // overwriting must work too
        let t = Store::load(&dir);
        assert_eq!(t.meta("a.txt").unwrap().tags.iter().next().unwrap(), "travel-plans");
        assert_eq!(t.categories, vec!["Notes".to_string()]);
        let mut t = t;
        t.remove_tag("a.txt", "travel-plans");
        t.set_category("a.txt", None);
        assert!(t.meta("a.txt").is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rename_keeps_metadata() {
        let mut s = Store::default();
        s.add_tag("old.txt", "keep");
        let before = vec![rec("old.txt", "same")];
        s.reconcile(&before);
        // file renamed outside the app: same size + mtime, new name
        let after = vec![rec("new name.txt", "same")];
        assert!(s.reconcile(&after));
        assert!(s.meta("new name.txt").unwrap().tags.contains("keep"));
        assert!(s.meta("old.txt").is_none());
    }

    #[test]
    fn walk_and_load_a_real_folder() {
        let dir = std::env::temp_dir().join(format!("txtdeck-walk-{}", std::process::id()));
        fs::create_dir_all(dir.join("Projects")).unwrap();
        fs::create_dir_all(dir.join(".hidden")).unwrap();
        fs::write(dir.join("Projects/Trip.txt"), "go to [[Packing]]").unwrap();
        fs::write(dir.join("Packing.md"), "bag").unwrap();
        fs::write(dir.join("image.png"), [0u8, 1, 2]).unwrap();
        fs::write(dir.join("blob.xyz"), [0u8, 1, 2, 3]).unwrap();
        fs::write(dir.join("notes.xyz"), "plain words").unwrap();
        fs::write(dir.join(".hidden/secret.txt"), "x").unwrap();
        fs::write(dir.join(STORE_FILE), "{}").unwrap();
        let mount = Mount { label: String::new(), path: dir.clone(), primary: true };
        let (walked, dirs) = walk(&mount);
        assert_eq!(dirs, vec!["Projects".to_string()]);
        let names: Vec<&str> = walked.iter().map(|w| w.rel.as_str()).collect();
        assert_eq!(names, vec!["Packing.md", "Projects/Trip.txt", "blob.xyz", "notes.xyz"]);
        let loaded: Vec<String> = walked.iter().filter_map(load).map(|r| r.rel).collect();
        assert_eq!(loaded, vec!["Packing.md", "Projects/Trip.txt", "notes.xyz"]); // blob.xyz is binary
        let trip = load(&walked[1]).unwrap();
        assert_eq!(trip.folder, "Projects");
        assert_eq!(trip.stem, "Trip");
        assert_eq!(trip.links, vec!["Packing"]);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn link_block_roundtrip() {
        let body = "Hello there.\nSecond line.";
        let one = with_link_block(body, &["A".into(), "B C".into()]);
        assert_eq!(one, "[[A]] [[B C]]\n\nHello there.\nSecond line.");
        let (links, rest) = split_link_block(&one);
        assert_eq!(links, vec!["A", "B C"]);
        assert_eq!(rest, body);
        // adding and removing keeps the content intact
        let two = with_link_block(&one, &["A".into(), "B C".into(), "D".into()]);
        assert!(two.starts_with("[[A]] [[B C]] [[D]]\n\nHello"));
        assert_eq!(with_link_block(&two, &[]), body);
        // a normal first line is never mistaken for a block
        assert!(split_link_block("See [[A]] for more\n\nx").0.is_empty());
        assert!(split_link_block("[[A]] and text\nx").0.is_empty());
        // windows line endings are kept
        let crlf = with_link_block("a\r\nb", &["X".into()]);
        assert_eq!(crlf, "[[X]]\r\n\r\na\r\nb");
        assert_eq!(split_link_block(&crlf).1, "a\r\nb");
        // an empty file works too
        assert_eq!(with_link_block("", &["X".into()]), "[[X]]\n\n");
    }

    #[test]
    fn mounts_map_paths_and_keys() {
        let primary = PathBuf::from("/notes");
        let m = Mounts::new(&primary, &[PathBuf::from("/other/Docs"), PathBuf::from("/more/Docs")]);
        assert_eq!(m.0[1].label, "Docs");
        assert_eq!(m.0[2].label, "Docs (2)");
        assert_eq!(m.rel_of(Path::new("/notes/a/b.txt")).unwrap(), "a/b.txt");
        assert_eq!(m.rel_of(Path::new("/other/Docs/x.txt")).unwrap(), "Docs/x.txt");
        assert_eq!(m.key_of(Path::new("/notes/a/b.txt")).unwrap(), "a/b.txt");
        assert_eq!(m.key_of(Path::new("/other/Docs/x.txt")).unwrap(), "/other/Docs/x.txt");
        assert_eq!(m.abs_of("Docs (2)/y/z.txt"), PathBuf::from("/more/Docs/y/z.txt"));
        assert_eq!(m.abs_of("a/b.txt"), PathBuf::from("/notes/a/b.txt"));
        assert!(m.is_base("") && m.is_base("Docs") && !m.is_base("a"));
    }

    #[test]
    fn rekey_follows_a_moved_folder() {
        let mut s = Store::default();
        s.add_tag("Projects/a.txt", "x");
        s.add_tag("Projects/sub/b.txt", "y");
        s.set_color("file:Projects/a.txt", Some(0xff0000));
        s.set_color("link:Projects/a.txt>Projects/sub/b.txt", Some(0x00ff00));
        s.rekey("Projects", "Work/Projects");
        assert!(s.meta("Work/Projects/a.txt").is_some() && s.meta("Work/Projects/sub/b.txt").is_some());
        assert!(s.meta("Projects/a.txt").is_none());
        assert_eq!(s.color("file:Work/Projects/a.txt"), Some(0xff0000));
        assert_eq!(s.color("link:Work/Projects/a.txt>Work/Projects/sub/b.txt"), Some(0x00ff00));
    }

    #[test]
    fn sub_categories_and_rename() {
        let mut s = Store::default();
        s.set_category("a.txt", Some("Work/Reports".into()));
        assert_eq!(s.category_paths(), vec!["Work".to_string(), "Work/Reports".to_string()]);
        s.set_color("cat:Work/Reports", Some(1));
        s.rename_category("Work", "Job/Work");
        assert_eq!(s.meta("a.txt").unwrap().category.as_deref(), Some("Job/Work/Reports"));
        assert_eq!(s.color("cat:Job/Work/Reports"), Some(1));
        assert!(!s.category_paths().contains(&"Work".to_string()));
    }

    #[test]
    fn undo_removes_and_redo_recreates_a_new_folder() {
        let dir = std::env::temp_dir().join(format!("txtdeck-undo-dir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let made = dir.join("Fresh");
        fs::create_dir_all(&made).unwrap();
        let mut store = Store::default();
        let mut snap = Snap::capture("new folder", &store, &[]);
        snap.dirs.push((made.clone(), false));
        let redo = snap.apply(&mut store).unwrap();
        assert!(!made.exists());
        let _ = redo.apply(&mut store).unwrap();
        assert!(made.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn undo_snapshot_restores_files_and_metadata() {
        let dir = std::env::temp_dir().join(format!("txtdeck-undo-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.txt");
        fs::write(&f, "original").unwrap();
        let mut store = Store::default();
        store.add_tag("a.txt", "one");
        let snap = Snap::capture("edit", &store, &[f.clone(), dir.join("new.txt")]);
        // the action: change the file, create another, change tags
        fs::write(&f, "changed").unwrap();
        fs::write(dir.join("new.txt"), "x").unwrap();
        store.add_tag("a.txt", "two");
        let redo = snap.apply(&mut store).unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "original");
        assert!(!dir.join("new.txt").exists());
        assert_eq!(store.meta("a.txt").unwrap().tags.len(), 1);
        let _undo_again = redo.apply(&mut store).unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "changed");
        assert!(dir.join("new.txt").exists());
        assert_eq!(store.meta("a.txt").unwrap().tags.len(), 2);
        // a move is reversed too
        let mut store = Store::default();
        let to = dir.join("moved.txt");
        let mut snap = Snap::capture("move", &store, &[]);
        move_path(&f, &to).unwrap();
        snap.moves.push((to.clone(), f.clone()));
        snap.apply(&mut store).unwrap();
        assert!(f.exists() && !to.exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn text_io_keeps_encoding() {
        let dir = std::env::temp_dir().join(format!("txtdeck-enc-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for enc in [Enc::Utf8, Enc::Utf8Bom, Enc::Utf16Le, Enc::Utf16Be] {
            let p = dir.join("t.txt");
            write_text(&p, "héllo\nworld", enc).unwrap();
            let (t, e) = read_text(&p).unwrap();
            assert_eq!(t, "héllo\nworld");
            assert_eq!(e, enc);
        }
        fs::remove_dir_all(&dir).ok();
    }
}

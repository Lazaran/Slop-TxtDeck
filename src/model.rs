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
    /// Path relative to the root, always with `/` separators.
    pub rel: String,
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
    pub size: u64,
    pub mtime: i64,
}

fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

fn ext_of(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name[i..].to_string(),
        _ => String::new(),
    }
}

/// Walk the root and list candidate text files (cheap: metadata only).
pub fn walk(root: &Path) -> Vec<Walked> {
    let mut out = Vec::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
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
                stack.push((entry.path(), rel));
            } else if ft.is_file() {
                let ext = ext_of(&name).trim_start_matches('.').to_ascii_lowercase();
                if BINARY_EXTS.contains(&ext.as_str()) {
                    continue;
                }
                let Ok(md) = entry.metadata() else { continue };
                let mtime = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                out.push(Walked { rel, size: md.len(), mtime });
            }
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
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
    FileRec { rel: w.rel.clone(), name, stem, ext, folder, size: w.size, mtime: w.mtime, ..Default::default() }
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
pub fn load(root: &Path, w: &Walked) -> Option<FileRec> {
    let mut rec = placeholder(w);
    let mut buf = Vec::new();
    let f = fs::File::open(root.join(&w.rel)).ok()?;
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

    pub fn set_category(&mut self, rel: &str, cat: Option<String>) {
        if let Some(c) = &cat {
            if !self.categories.contains(c) {
                self.categories.push(c.clone());
            }
        }
        self.meta_mut(rel).category = cat;
        self.prune_empty();
    }

    pub fn prune_empty(&mut self) {
        self.files.retain(|_, m| !m.is_empty());
    }

    /// Keep the store in step with the files on disk. Returns true if anything changed.
    /// A file that vanished and a new file with identical (size, mtime) are treated as a rename.
    pub fn reconcile(&mut self, files: &[Arc<FileRec>]) -> bool {
        let mut changed = false;
        let present: BTreeSet<&str> = files.iter().map(|f| f.rel.as_str()).collect();
        let mut sig_to_new: HashMap<(u64, i64), Vec<&str>> = HashMap::new();
        for f in files {
            if !self.files.contains_key(&f.rel) {
                sig_to_new.entry((f.size, f.mtime)).or_default().push(&f.rel);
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
            if let Some(m) = self.files.get_mut(&f.rel) {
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
// Opening files
// ---------------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Editor {
    /// Whatever Windows has set for that file type (Notepad for .txt by default).
    #[default]
    System,
    Notepad,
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
        let mut r = placeholder(&Walked { rel: rel.into(), size: text.len() as u64, mtime: 100 });
        fill(&mut r, text);
        Arc::new(r)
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
        let walked = walk(&dir);
        let names: Vec<&str> = walked.iter().map(|w| w.rel.as_str()).collect();
        assert_eq!(names, vec!["Packing.md", "Projects/Trip.txt", "blob.xyz", "notes.xyz"]);
        let loaded: Vec<String> = walked.iter().filter_map(|w| load(&dir, w)).map(|r| r.rel).collect();
        assert_eq!(loaded, vec!["Packing.md", "Projects/Trip.txt", "notes.xyz"]); // blob.xyz is binary
        let trip = load(&dir, &walked[1]).unwrap();
        assert_eq!(trip.folder, "Projects");
        assert_eq!(trip.stem, "Trip");
        assert_eq!(trip.links, vec!["Packing"]);
        fs::remove_dir_all(&dir).ok();
    }
}

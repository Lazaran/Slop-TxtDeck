#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod anim;
mod theme;
mod cloud;
mod gl_points;
mod model;
mod ui;

use eframe::egui::{self, Color32};
use model::{Editor, FileRec, Graph, Mounts, Snap, Store};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum AfterOpen {
    #[default]
    Stay,
    Close,
    Back,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum View {
    #[default]
    Cards,
    Cloud,
    List,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Pivot {
    /// Rotate around the point you pressed on (the file, cloud or spot under the cursor).
    #[default]
    PressPoint,
    /// Always rotate around the middle of the scene.
    Origin,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum GroupBy {
    #[default]
    Folder,
    Category,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum SortKey {
    #[default]
    Modified,
    Name,
    Size,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub root: Option<String>,
    /// Extra connected folders (the metadata file still lives in `root`).
    pub extra_roots: Vec<String>,
    /// Minutes between automatic rescans; 0 = off (the folder watcher still runs).
    pub rescan_mins: u32,
    pub pivot: Pivot,
    pub cloud_layout: cloud::PosMode,
    pub show_side: bool,
    pub show_detail: bool,
    pub show_activity: bool,
    pub show_status: bool,
    /// Where every panel and view sits (None = the default arrangement).
    pub dock: Option<egui_dock::DockState<ui::Tab>>,
    /// Other windows and what is docked in each.
    pub windows: Vec<ui::WinCfg>,
    pub interp: anim::InterpCfg,
    pub after_open: AfterOpen,
    pub editor: Editor,
    pub dark: bool,
    /// The active style (None = the built-in Classic dark or light, following `dark`).
    pub theme: Option<theme::ThemeDef>,
    /// Themes saved by the user.
    pub user_themes: Vec<theme::ThemeDef>,
    /// The theme the "Reset" button returns to (set with "Save current style as default theme").
    pub default_theme: Option<theme::ThemeDef>,
    pub view: View,
    pub group_by: GroupBy,
    pub sort_key: SortKey,
    pub sort_desc: bool,
    /// How big the points in the cloud are (1 = the smallest size we used to draw).
    pub point_scale: f32,
    /// Seconds the pointer must rest on a point before its name (and category) appears.
    pub name_delay: f32,
    /// ... before its tags appear.
    pub tag_delay: f32,
    /// ... on a cloud or link before its info menu appears.
    pub cloud_delay: f32,
}

impl Config {
    pub fn active_theme(&self) -> theme::ThemeDef {
        self.theme.clone().unwrap_or_else(|| if self.dark { theme::ThemeDef::classic() } else { theme::ThemeDef::classic_light() })
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            root: None,
            extra_roots: Vec::new(),
            rescan_mins: 5,
            pivot: Pivot::PressPoint,
            cloud_layout: cloud::PosMode::Linked,
            show_side: true,
            show_detail: true,
            show_activity: true,
            show_status: true,
            dock: None,
            windows: Vec::new(),
            interp: anim::InterpCfg::default(),
            after_open: AfterOpen::Stay,
            editor: Editor::System,
            dark: true,
            theme: None,
            user_themes: Vec::new(),
            default_theme: None,
            view: View::Cards,
            group_by: GroupBy::Folder,
            sort_key: SortKey::Modified,
            sort_desc: true,
            point_scale: 2.0,
            name_delay: 0.25,
            tag_delay: 0.25,
            cloud_delay: 2.0,
        }
    }
}

/// Settings live next to the exe when that folder is writable (portable), else in the user's profile.
pub fn themes_dir() -> PathBuf {
    let d = config_path().parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(".")).join("themes");
    d
}

fn config_path() -> PathBuf {
    if let Ok(p) = std::env::var("TXTDECK_CONFIG") {
        return PathBuf::from(p);
    }
    let name = "txtdeck-settings.json";
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        let p = dir.join(name);
        if p.exists() {
            return p;
        }
        let probe = dir.join(".txtdeck-write-test");
        if std::fs::write(&probe, b"x").is_ok() {
            let _ = std::fs::remove_file(&probe);
            return p;
        }
    }
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("TxtDeck");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(name)
}

// ---------------------------------------------------------------------------------------------
// Background scanner
// ---------------------------------------------------------------------------------------------

pub enum Cmd {
    Scan,
}

pub struct Snapshot {
    pub files: Vec<Arc<FileRec>>,
    /// Every folder (including empty ones), as display paths.
    pub dirs: Vec<String>,
    /// True once every file's content has been read.
    pub done: bool,
    pub ms: u64,
}

fn spawn_worker(mounts: Mounts, ctx: egui::Context) -> (Sender<Cmd>, Receiver<Snapshot>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();
    let (snap_tx, snap_rx) = mpsc::channel::<Snapshot>();
    let _ = cmd_tx.send(Cmd::Scan);
    thread::spawn(move || {
        let mut cache: HashMap<String, Arc<FileRec>> = HashMap::new();
        let mut rejected: HashMap<String, (u64, i64)> = HashMap::new();
        loop {
            if cmd_rx.recv().is_err() {
                return;
            }
            // wait until the folders have been quiet for a moment (editors write in bursts)
            loop {
                match cmd_rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(_) => continue,
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            let t0 = Instant::now();
            let mut walked: Vec<model::Walked> = Vec::new();
            let mut dirs: Vec<String> = Vec::new();
            for m in &mounts.0 {
                let (w, d) = model::walk(m);
                walked.extend(w);
                dirs.extend(d);
            }
            walked.retain(|w| rejected.get(&w.rel) != Some(&(w.size, w.mtime)));
            walked.sort_by(|a, b| a.rel.cmp(&b.rel));
            dirs.sort();
            let mut next: HashMap<String, Arc<FileRec>> = HashMap::new();
            let mut todo = Vec::new();
            for w in &walked {
                match cache.get(&w.rel) {
                    Some(c) if c.loaded && c.size == w.size && c.mtime == w.mtime && c.abs == w.abs => {
                        next.insert(w.rel.clone(), c.clone());
                    }
                    _ => {
                        todo.push(w.clone());
                        next.insert(w.rel.clone(), Arc::new(model::placeholder(w)));
                    }
                }
            }
            let collect = |next: &HashMap<String, Arc<FileRec>>| -> Vec<Arc<FileRec>> {
                walked.iter().filter_map(|w| next.get(&w.rel).cloned()).collect()
            };
            let send = |files: Vec<Arc<FileRec>>, done: bool, t0: Instant| {
                let _ = snap_tx.send(Snapshot { files, dirs: dirs.clone(), done, ms: t0.elapsed().as_millis() as u64 });
                ctx.request_repaint();
            };
            send(collect(&next), todo.is_empty(), t0);
            let total = todo.len();
            for (n, chunk) in todo.chunks(120).enumerate() {
                for w in chunk {
                    match model::load(w) {
                        Some(rec) => {
                            next.insert(w.rel.clone(), Arc::new(rec));
                        }
                        None => {
                            next.remove(&w.rel);
                            rejected.insert(w.rel.clone(), (w.size, w.mtime));
                        }
                    }
                }
                let done = (n + 1) * 120 >= total;
                send(collect(&next), done, t0);
            }
            cache = next;
        }
    });
    (cmd_tx, snap_rx)
}

fn start_watcher(mounts: &Mounts, tx: Sender<Cmd>) -> Option<RecommendedWatcher> {
    let bases: Vec<PathBuf> = mounts.0.iter().map(|m| m.path.clone()).collect();
    let check = bases.clone();
    let mut w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(ev) = res else {
            let _ = tx.send(Cmd::Scan);
            return;
        };
        if matches!(ev.kind, EventKind::Access(_)) {
            return;
        }
        let relevant = ev.paths.iter().any(|p| {
            let base = check.iter().find(|b| p.starts_with(b));
            let rel = base.and_then(|b| p.strip_prefix(b).ok()).unwrap_or(p);
            !rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        });
        if relevant {
            let _ = tx.send(Cmd::Scan);
        }
    })
    .ok()?;
    let mut any = false;
    for b in &bases {
        any |= w.watch(b, RecursiveMode::Recursive).is_ok();
    }
    any.then_some(w)
}

// ---------------------------------------------------------------------------------------------
// Derived data (everything the screens need, recomputed when something changes)
// ---------------------------------------------------------------------------------------------

pub struct Derived {
    /// Files shown as cards (filters applied, sorted).
    pub cards: Vec<usize>,
    /// Passes folder + category + search filters.
    pub visible: Vec<bool>,
    /// Passes category + search filters (the List view has its own folder tree).
    pub visible_no_folder: Vec<bool>,
    /// Has the lit tag (true for everything when no tag is lit).
    pub lit: Vec<bool>,
    pub cat_of: Vec<Option<usize>>,
    /// All category paths (index = `cat_of` value) and their colors (0xRRGGBB).
    pub cats: Vec<String>,
    pub cat_rgb: Vec<u32>,
    /// (folder path, files inside including sub-folders)
    pub folders: Vec<(String, usize)>,
    pub tags: Vec<(String, usize)>,
    /// Cloud of each file, and the clouds themselves (parents before children).
    pub group_of: Vec<usize>,
    pub groups: Vec<Group>,
    pub layout: Arc<cloud::Layout>,
    /// Identifies what the layout was computed from (see `layout_sig`).
    pub layout_sig: u64,
    pub activity: [u32; 30],
    pub max_size: u64,
    pub now: i64,
}

/// One cloud in the cloud view.
#[derive(Clone, Debug)]
pub struct Group {
    /// Shown name.
    pub label: String,
    /// Folder path (display form) or category path; "" for the root / uncategorized cloud.
    pub path: String,
    pub parent: Option<usize>,
    /// The root cloud, a connected base folder and "Uncategorized" cannot be moved.
    pub fixed: bool,
}

pub fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[derive(Default)]
pub struct Filters {
    pub search: String,
    pub folder: Option<String>,
    /// Selected categories: files in any of them show (empty = all).
    pub categories: Vec<String>,
    /// Selected tags: files with any of them light up (empty = none lit).
    pub tags: Vec<String>,
}

impl Filters {
    pub fn has_tag(&self, t: &str) -> bool {
        self.tags.iter().any(|x| x == t)
    }
    pub fn has_category(&self, c: &str) -> bool {
        self.categories.iter().any(|x| x == c)
    }
    pub fn toggle_tag(&mut self, t: &str) {
        if let Some(p) = self.tags.iter().position(|x| x == t) {
            self.tags.remove(p);
        } else {
            self.tags.push(t.to_string());
        }
    }
    pub fn toggle_category(&mut self, c: &str) {
        if let Some(p) = self.categories.iter().position(|x| x == c) {
            self.categories.remove(p);
        } else {
            self.categories.push(c.to_string());
        }
    }
}

/// A file is in category `c` when its category is `c` or anything below it.
pub fn category_matches(cat: Option<&str>, c: &str) -> bool {
    cat.is_some_and(|x| x == c || x.starts_with(&format!("{c}/")))
}

pub fn derive(
    files: &[Arc<FileRec>],
    dirs: &[String],
    graph: &Graph,
    mounts: &Mounts,
    store: &Store,
    cfg: &Config,
    f: &Filters,
    prev: Option<&Derived>,
) -> Derived {
    let now = now_secs();
    let n = files.len();
    let cats = store.category_paths();
    let top_order: Vec<&str> = store.categories.iter().filter(|c| !c.contains('/')).map(String::as_str).collect();
    let cat_rgb: Vec<u32> = cats
        .iter()
        .map(|c| {
            // own color, else the nearest ancestor's, else the palette slot of its top-level category
            let mut cur = c.as_str();
            loop {
                if let Some(v) = store.color(&format!("cat:{cur}")) {
                    break v;
                }
                match cur.rsplit_once('/') {
                    Some((a, _)) => cur = a,
                    None => break model::CAT_PALETTE[top_order.iter().position(|t| *t == cur).unwrap_or(0) % 8],
                }
            }
        })
        .collect();
    let cat_of: Vec<Option<usize>> = files
        .iter()
        .map(|x| store.meta(&x.key).and_then(|m| m.category.as_ref()).and_then(|c| cats.iter().position(|s| s == c)))
        .collect();

    let terms: Vec<String> = f.search.to_lowercase().split_whitespace().map(str::to_string).collect();
    let mut visible = vec![true; n];
    let mut visible_no_folder = vec![true; n];
    let mut lit = vec![true; n];
    for (i, x) in files.iter().enumerate() {
        let meta = store.meta(&x.key);
        let folder_ok = match &f.folder {
            Some(fo) => x.folder == *fo || x.folder.starts_with(&format!("{fo}/")),
            None => true,
        };
        let cat_ok = f.categories.is_empty() || f.categories.iter().any(|c| category_matches(meta.and_then(|m| m.category.as_deref()), c));
        if !f.tags.is_empty() {
            lit[i] = meta.map(|m| f.tags.iter().any(|t| m.tags.contains(t))).unwrap_or(false);
        }
        let search_ok = terms.is_empty() || {
            let mut hay = x.name.to_lowercase();
            if let Some(m) = meta {
                for t in &m.tags {
                    hay.push(' ');
                    hay.push_str(t);
                }
                if let Some(c) = &m.category {
                    hay.push(' ');
                    hay.push_str(&c.to_lowercase());
                }
            }
            terms.iter().all(|t| hay.contains(t.as_str()) || x.lower.contains(t.as_str()))
        };
        visible_no_folder[i] = cat_ok && search_ok;
        visible[i] = folder_ok && cat_ok && search_ok;
    }

    let mut cards: Vec<usize> = (0..n).filter(|&i| visible[i]).collect();
    match cfg.sort_key {
        SortKey::Name => cards.sort_by_key(|&i| files[i].name.to_lowercase()),
        SortKey::Modified => cards.sort_by_key(|&i| files[i].mtime),
        SortKey::Size => cards.sort_by_key(|&i| files[i].size),
    }
    if cfg.sort_desc {
        cards.reverse();
    }

    let mut fc: BTreeMap<String, usize> = BTreeMap::new();
    for d in dirs {
        let mut path = String::new();
        for part in d.split('/').filter(|p| !p.is_empty()) {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(part);
            fc.entry(path.clone()).or_default();
        }
    }
    for x in files {
        let mut path = String::new();
        for part in x.folder.split('/').filter(|p| !p.is_empty()) {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(part);
            *fc.entry(path.clone()).or_default() += 1;
        }
    }

    // clouds
    let folders: Vec<(String, usize)> = fc.into_iter().collect();
    let mut groups: Vec<Group> = Vec::new();
    let group_of: Vec<usize> = match cfg.group_by {
        GroupBy::Folder => {
            groups.push(Group { label: "(root)".into(), path: String::new(), parent: None, fixed: true });
            let mut idx: HashMap<String, usize> = HashMap::new();
            for (p, _) in &folders {
                let base = mounts.is_base(p);
                let parent = if base { None } else { p.rsplit_once('/').and_then(|(a, _)| idx.get(a).copied()) };
                let label = p.rsplit('/').next().unwrap_or(p).to_string();
                idx.insert(p.clone(), groups.len());
                groups.push(Group { label, path: p.clone(), parent, fixed: base });
            }
            files.iter().map(|x| if x.folder.is_empty() { 0 } else { idx.get(&x.folder).copied().unwrap_or(0) }).collect()
        }
        GroupBy::Category => {
            let mut idx: HashMap<String, usize> = HashMap::new();
            for c in &cats {
                let parent = c.rsplit_once('/').and_then(|(a, _)| idx.get(a).copied());
                let label = c.rsplit('/').next().unwrap_or(c).to_string();
                idx.insert(c.clone(), groups.len());
                groups.push(Group { label, path: c.clone(), parent, fixed: false });
            }
            let none = groups.len();
            groups.push(Group { label: "Uncategorized".into(), path: String::new(), parent: None, fixed: true });
            cat_of.iter().map(|c| c.unwrap_or(none)).collect()
        }
    };

    // The layout only depends on structure, not on filters, so it is reused while that is unchanged.
    let links: Vec<(usize, usize)> = (0..files.len()).flat_map(|i| graph.out.get(i).into_iter().flatten().map(move |&j| (i, j))).collect();
    let mut age: Vec<f32> = vec![0.0; n];
    if cfg.cloud_layout == cloud::PosMode::Age && n > 1 {
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(files[i].mtime + files[i].created.min(files[i].mtime)));
        for (rank, &i) in order.iter().enumerate() {
            age[i] = rank as f32 / (n - 1) as f32;
        }
    }
    let layout_sig = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        cfg.cloud_layout.hash(&mut h);
        group_of.hash(&mut h);
        groups.iter().map(|g| g.parent).collect::<Vec<_>>().hash(&mut h);
        links.hash(&mut h);
        if cfg.cloud_layout == cloud::PosMode::Age {
            files.iter().map(|x| (x.mtime, x.created)).collect::<Vec<_>>().hash(&mut h);
        }
        h.finish()
    };
    let layout = match prev {
        Some(p) if p.layout_sig == layout_sig && !p.groups.is_empty() => p.layout.clone(),
        _ => {
            let parents: Vec<Option<usize>> = groups.iter().map(|g| g.parent).collect();
            Arc::new(cloud::layout(&cloud::Input { parents: &parents, group_of: &group_of, links: &links, age: &age, mode: cfg.cloud_layout }))
        }
    };

    let mut activity = [0u32; 30];
    for x in files {
        let days = (now - x.mtime).div_euclid(86_400);
        if (0..30).contains(&days) {
            activity[29 - days as usize] += 1;
        }
    }

    Derived {
        cards,
        visible,
        visible_no_folder,
        lit,
        cat_of,
        cats,
        cat_rgb,
        folders,
        tags: store.all_tags(),
        group_of,
        groups,
        layout,
        layout_sig,
        activity,
        max_size: files.iter().map(|x| x.size).max().unwrap_or(1).max(1),
        now,
    }
}

// ---------------------------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------------------------

/// What a color belongs to (and the key it is stored under).
#[derive(Clone, Debug, PartialEq)]
pub enum ColorTarget {
    Category(String),
    Tag(String),
    /// store key of the file
    Point(String),
    /// store keys of the two files
    Link(String, String),
    /// display path of the folder
    Folder(String),
}

impl ColorTarget {
    pub fn key(&self) -> String {
        match self {
            ColorTarget::Category(c) => format!("cat:{c}"),
            ColorTarget::Tag(t) => format!("tag:{t}"),
            ColorTarget::Point(k) => format!("file:{k}"),
            ColorTarget::Link(a, b) => format!("link:{a}>{b}"),
            ColorTarget::Folder(p) => format!("folder:{p}"),
        }
    }
    pub fn title(&self) -> String {
        match self {
            ColorTarget::Category(c) => format!("Category color · {c}"),
            ColorTarget::Tag(t) => format!("Tag color · #{t}"),
            ColorTarget::Point(_) => "Point color".into(),
            ColorTarget::Link(..) => "Link color".into(),
            ColorTarget::Folder(p) => format!("Cloud color · {}", if p.is_empty() { "(root)" } else { p }),
        }
    }
}

/// What the user grabbed in the cloud view.
#[derive(Clone, Debug, PartialEq)]
pub enum DragKind {
    /// display path of the file
    Node(String),
    /// index of the cloud
    Group(usize),
}

/// What a right click in the cloud view landed on.
#[derive(Clone, Debug, PartialEq)]
pub enum CloudTarget {
    Node(String),
    Link(String, String),
    Group(usize),
    Space,
}

#[derive(Clone, Copy, PartialEq)]
pub enum RenameKind {
    File,
    Folder,
    Category,
    Tag,
}

pub enum Dialog {
    Color { target: ColorTarget, color: Color32, started: bool },
    NewCategory { parent: String, name: String, error: String },
    NewFile { name: String, folder: String, category: Option<String>, error: String },
    NewFolder { name: String, parent: String, error: String },
    Rename { kind: RenameKind, target: String, name: String, error: String },
    /// Deleting a tag or category: the name must be typed first.
    /// The theme manager window.
    Themes { msg: String, import_path: String },
    TypeToDelete { kind: RenameKind, target: String, typed: String },
    ConfirmDelete { rel: String },
    ConfirmDeleteMany { rels: Vec<String> },
    ConfirmMove { plans: Vec<MovePlan> },
    DeleteFolder { path: String },
    Interp,
}

/// One item in a move, with the name it will have after the move (numbered when that name is taken).
#[derive(Clone, Debug)]
pub struct MovePlan {
    pub rel: String,
    pub is_folder: bool,
    pub target: String,
    pub old_name: String,
    pub new_name: String,
}

/// `name` if it is free, otherwise "stem (2).ext", "stem (3).ext"… (folders: "name (2)"). `taken` holds lowercase names.
pub fn unique_name(name: &str, is_folder: bool, taken: &std::collections::HashSet<String>) -> String {
    if !taken.contains(&name.to_lowercase()) {
        return name.to_string();
    }
    let (stem, ext) = if is_folder { (name, String::new()) } else {
        match name.rfind('.') {
            Some(i) if i > 0 => (&name[..i], name[i..].to_string()),
            _ => (name, String::new()),
        }
    };
    for n in 2.. {
        let c = format!("{stem} ({n}){ext}");
        if !taken.contains(&c.to_lowercase()) {
            return c;
        }
    }
    unreachable!()
}

pub struct App {
    pub cfg: Config,
    pub cfg_path: PathBuf,
    pub mounts: Mounts,
    /// The main folder (holds `.txtdeck.json`).
    pub root: Option<PathBuf>,
    pub files: Arc<Vec<Arc<FileRec>>>,
    pub dirs: Vec<String>,
    pub graph: Arc<Graph>,
    pub store: Store,
    pub store_dirty: bool,
    pub last_save: Instant,
    pub derived: Arc<Derived>,
    pub dirty: bool,
    pub filters: Filters,
    pub selected: Option<String>,
    /// Folder that "new file" goes to (display path, "" = root).
    pub sel_folder: Option<String>,
    pub cam: cloud::Camera,
    pub dock: Option<egui_dock::DockState<ui::Tab>>,
    pub dock_json: String,
    pub dock_reset: bool,
    pub windows: Vec<ui::Win>,
    pub dock_cmds: Vec<ui::DockCmd>,
    pub win_list: Vec<(u64, String)>,
    pub next_win: u64,
    /// A tab being dragged: which, from which window (0 = main), where the pointer is on the screen.
    pub tab_drag: Option<(ui::Tab, u64, egui::Pos2)>,
    /// Every window's content area in screen coordinates (0 = main).
    pub win_rects: Vec<(u64, egui::Rect)>,
    /// The window that has the keyboard focus (dialogs open there).
    pub focus_win: u64,
    pub anim: anim::Anim,
    /// new key -> old key for files that were just moved (so they glide from where they were)
    pub key_alias: HashMap<String, String>,
    /// new cloud id -> the id it had before a move, so the cloud can glide from where it was
    pub group_alias: HashMap<String, String>,
    /// where a dragged file was let go: (old key, spot in the scene, time)
    pub drop_from: Option<(String, cloud::V3, f64)>,
    pub zoom_goal: f32,
    pub theme_anim: Option<(ui::Theme, f64)>,
    pub cam_anim: Option<(cloud::Camera, cloud::Camera, f64)>,
    pub list_anim: Option<ui::ListAnim>,
    pub gl_points: Arc<gl_points::Shared>,
    pub interp_preview: Option<f64>,
    pub interp_name: String,
    #[cfg(debug_assertions)]
    pub shot_dialog_done: bool,
    pub rot_pivot: Option<cloud::V3>,
    pub status: String,
    pub scan_done: bool,
    pub scan_ms: u64,
    pub last_scan: Instant,
    pub worker: Option<(Sender<Cmd>, Receiver<Snapshot>)>,
    pub watcher: Option<RecommendedWatcher>,
    pub sent_back: bool,
    pub root_input: String,
    pub new_tag: String,
    pub new_cat: String,
    pub link_query: String,
    pub focus_search: bool,
    pub show_all_tags: bool,
    /// (adding an extra folder?, result)
    pub picker: Option<(bool, Receiver<Option<PathBuf>>)>,
    pub undo: Vec<Snap>,
    pub redo: Vec<Snap>,
    pub dialog: Option<Dialog>,
    pub list_collapsed: HashSet<String>,
    /// List view sort: column (0 name, 1 category, 2 tags, 3 links, 4 created) and direction.
    pub list_sort: (u8, bool),
    pub cloud_menu: Option<CloudTarget>,
    pub cloud_drag: Option<DragKind>,
    pub press_hit: Option<DragKind>,
    pub drag_ended: bool,
    /// List view: (is a folder, rel path / folder path) pressed with the left button, and the one being carried.
    pub list_press: Option<(bool, String)>,
    pub list_drag: Option<(bool, String)>,
    /// List view multi-selection (relative paths of files) and the anchor for shift-click ranges.
    pub list_sel: HashSet<String>,
    pub list_anchor: Option<String>,
    pub ctx: egui::Context,
}

const UNDO_LIMIT: usize = 25;

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> App {
        let cfg_path = config_path();
        let cfg: Config = std::fs::read(&cfg_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        ui::setup_fonts(&cc.egui_ctx);
        ui::apply_theme(&cc.egui_ctx, &cfg.active_theme());
        let args: Vec<String> = std::env::args().skip(1).collect();
        let arg_root = args.first().map(PathBuf::from).filter(|p| p.is_dir());
        let start = arg_root.clone().or_else(|| cfg.root.as_ref().map(PathBuf::from).filter(|p| p.is_dir()));
        let cfg_dock = cfg.dock.clone();
        let mut app = App {
            cfg,
            cfg_path,
            mounts: Mounts::default(),
            root: None,
            files: Arc::new(Vec::new()),
            dirs: Vec::new(),
            graph: Arc::new(Graph::default()),
            store: Store::default(),
            store_dirty: false,
            last_save: Instant::now(),
            derived: Arc::new(derive(&[], &[], &Graph::default(), &Mounts::default(), &Store::default(), &Config::default(), &Filters::default(), None)),
            dirty: false,
            filters: Filters::default(),
            selected: None,
            sel_folder: None,
            cam: cloud::Camera::default(),
            dock: cfg_dock,
            dock_json: String::new(),
            dock_reset: false,
            windows: Vec::new(),
            dock_cmds: Vec::new(),
            win_list: Vec::new(),
            next_win: 0,
            tab_drag: None,
            win_rects: Vec::new(),
            focus_win: 0,
            anim: anim::Anim::default(),
            key_alias: HashMap::new(),
            group_alias: HashMap::new(),
            drop_from: None,
            zoom_goal: 1.25,
            theme_anim: None,
            cam_anim: None,
            list_anim: None,
            gl_points: Arc::new(gl_points::Shared::default()),
            interp_preview: None,
            interp_name: String::new(),
            #[cfg(debug_assertions)]
            shot_dialog_done: false,
            rot_pivot: None,
            status: String::new(),
            scan_done: false,
            scan_ms: 0,
            last_scan: Instant::now(),
            worker: None,
            watcher: None,
            sent_back: false,
            root_input: String::new(),
            new_tag: String::new(),
            new_cat: String::new(),
            link_query: String::new(),
            focus_search: false,
            show_all_tags: false,
            picker: None,
            undo: Vec::new(),
            redo: Vec::new(),
            dialog: None,
            list_collapsed: HashSet::new(),
            list_sort: (0, true),
            cloud_menu: None,
            cloud_drag: None,
            press_hit: None,
            drag_ended: false,
            list_press: None,
            list_drag: None,
            list_sel: HashSet::new(),
            list_anchor: None,
            ctx: cc.egui_ctx.clone(),
        };
        if let Some(p) = start {
            let keep = arg_root.is_none();
            app.set_root(p, keep);
        }
        // windows that were open last time come back where they were
        let main = app.dock.clone().unwrap_or_else(ui::default_dock);
        app.windows = ui::windows_from_cfg(&app.cfg.windows.clone(), &main);
        app.next_win = app.windows.iter().map(|w| w.id).max().unwrap_or(0);
        app
    }

    /// Switch to another style with the glide between old and new.
    pub fn set_theme(&mut self, ctx: &egui::Context, def: theme::ThemeDef) {
        let from = ui::theme_of(&self.cfg.active_theme());
        self.cfg.dark = def.dark;
        self.cfg.theme = Some(def);
        self.theme_anim = Some((from, ctx.input(|i| i.time)));
        self.save_config();
    }

    pub fn save_config(&self) {
        if let Ok(json) = serde_json::to_vec_pretty(&self.cfg) {
            let _ = std::fs::write(&self.cfg_path, json);
        }
    }

    /// Choose the main folder. `keep_extras`: keep the connected extra folders from the settings.
    pub fn set_root(&mut self, path: PathBuf, keep_extras: bool) {
        self.flush_store();
        self.store = Store::load(&path);
        self.undo.clear();
        self.redo.clear();
        self.filters = Filters::default();
        self.selected = None;
        self.sel_folder = None;
        self.cfg.root = Some(path.to_string_lossy().to_string());
        if !keep_extras {
            self.cfg.extra_roots.clear();
        }
        self.root_input = path.to_string_lossy().to_string();
        self.root = Some(path);
        self.save_config();
        self.restart_scan();
    }

    /// (Re)start the scanner and watcher for the current set of connected folders.
    fn restart_scan(&mut self) {
        let Some(root) = self.root.clone() else { return };
        self.watcher = None;
        self.worker = None;
        let extras: Vec<PathBuf> = self.cfg.extra_roots.iter().map(PathBuf::from).filter(|p| p.is_dir()).collect();
        self.mounts = Mounts::new(&root, &extras);
        self.files = Arc::new(Vec::new());
        self.dirs.clear();
        self.graph = Arc::new(Graph::default());
        self.scan_done = false;
        let (tx, rx) = spawn_worker(self.mounts.clone(), self.ctx.clone());
        self.watcher = start_watcher(&self.mounts, tx.clone());
        if self.watcher.is_none() {
            self.status = "Could not watch the folders for changes; use Preferences > Rescan now.".into();
        }
        self.worker = Some((tx, rx));
        self.last_scan = Instant::now();
        self.dirty = true;
    }

    pub fn add_mount(&mut self, path: PathBuf) {
        let s = path.to_string_lossy().to_string();
        if Some(&path) == self.root.as_ref() || self.cfg.extra_roots.contains(&s) {
            self.status = "That folder is already connected.".into();
            return;
        }
        self.cfg.extra_roots.push(s);
        self.save_config();
        self.restart_scan();
    }

    pub fn remove_mount(&mut self, path: &str) {
        self.cfg.extra_roots.retain(|p| p != path);
        self.save_config();
        self.restart_scan();
    }

    pub fn rescan(&mut self) {
        self.last_scan = Instant::now();
        if let Some((tx, _)) = &self.worker {
            let _ = tx.send(Cmd::Scan);
        }
    }

    fn poll_worker(&mut self) {
        let mut latest: Option<Snapshot> = None;
        if let Some((_, rx)) = &self.worker {
            while let Ok(s) = rx.try_recv() {
                latest = Some(s);
            }
        }
        if let Some(s) = latest {
            self.scan_done = s.done;
            self.scan_ms = s.ms;
            self.graph = Arc::new(Graph::build(&s.files));
            if s.done && self.store.reconcile(&s.files) {
                self.store_dirty = true;
            }
            self.dirs = s.dirs;
            self.files = Arc::new(s.files);
            self.dirty = true;
        }
    }

    pub fn flush_store(&mut self) {
        if !self.store_dirty {
            return;
        }
        if let Some(root) = &self.root {
            if let Err(e) = self.store.save(root) {
                self.status = format!("Could not save tags: {e}");
            }
        }
        self.store_dirty = false;
        self.last_save = Instant::now();
    }

    pub fn mark_store_changed(&mut self) {
        self.store_dirty = true;
        self.dirty = true;
    }

    pub fn sel_index(&self) -> Option<usize> {
        let rel = self.selected.as_ref()?;
        self.files.binary_search_by(|f| f.rel.as_str().cmp(rel.as_str())).ok()
    }

    pub fn index_of(&self, rel: &str) -> Option<usize> {
        self.files.binary_search_by(|f| f.rel.as_str().cmp(rel)).ok()
    }

    pub fn open_selected(&mut self, ctx: &egui::Context) {
        let Some(i) = self.sel_index() else { return };
        let path = self.files[i].abs.clone();
        match model::open_file(&path, self.cfg.editor) {
            Ok(()) => {
                self.status = format!("Opened {}", self.files[i].name);
                match self.cfg.after_open {
                    AfterOpen::Stay => {}
                    AfterOpen::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    AfterOpen::Back => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnBottom));
                        self.sent_back = true;
                    }
                }
            }
            Err(e) => self.status = format!("Could not open {}: {e}", self.files[i].name),
        }
    }

    pub fn browse(&mut self, add: bool) {
        if self.picker.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(pick_folder());
            ctx.request_repaint();
        });
        self.picker = Some((add, rx));
    }

    // ---- undo / redo ------------------------------------------------------------------------

    /// Call BEFORE changing tags, categories, colors or files: remembers how things were.
    pub fn checkpoint(&mut self, label: &str, paths: &[PathBuf]) {
        self.undo.push(Snap::capture(label, &self.store, paths));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Record a folder that has just been made, so that undo can remove it.
    pub fn note_dir(&mut self, dir: PathBuf) {
        if let Some(s) = self.undo.last_mut() {
            s.dirs.push((dir, false));
        }
    }

    /// Record a rename that has just happened, so that undo can reverse it.
    pub fn note_move(&mut self, from: PathBuf, to: PathBuf) {
        if let Some(s) = self.undo.last_mut() {
            s.moves.push((to, from));
        }
    }

    /// Tell the cloud which files are about to change place, so that it flies them there like a drag would.
    /// Clouds under folder `old` become clouds under `new`: remember it so they glide instead of growing from nothing.
    fn alias_dirs(&mut self, old: &str, new: &str) {
        for d in self.dirs.clone() {
            if let Some(tail) = d.strip_prefix(old).filter(|t| t.is_empty() || t.starts_with('/')) {
                self.group_alias.insert(format!("f:{new}{tail}"), format!("f:{d}"));
            }
        }
    }

    fn alias_moves(&mut self, moves: &[(PathBuf, PathBuf)]) {
        for (from, to) in moves {
            if let (Some(o), Some(n)) = (self.mounts.rel_of(from), self.mounts.rel_of(to)) {
                if self.dirs.iter().any(|d| *d == o) {
                    self.alias_dirs(&o, &n);
                }
            }
            for f in self.files.iter() {
                let new_abs = if f.abs == *from {
                    to.clone()
                } else if let Ok(rest) = f.abs.strip_prefix(from) {
                    to.join(rest)
                } else {
                    continue;
                };
                if let Some(nk) = self.mounts.key_of(&new_abs) {
                    self.key_alias.insert(nk, f.key.clone());
                }
            }
        }
    }

    pub fn undo(&mut self) {
        let Some(snap) = self.undo.pop() else { return };
        self.alias_moves(&snap.moves.clone());
        let label = snap.label.clone();
        match snap.apply(&mut self.store) {
            Ok(inv) => {
                self.redo.push(inv);
                self.status = format!("Undid: {label}");
                self.after_history();
            }
            Err(e) => self.status = format!("Could not undo {label}: {e}"),
        }
    }

    pub fn redo(&mut self) {
        let Some(snap) = self.redo.pop() else { return };
        self.alias_moves(&snap.moves.clone());
        let label = snap.label.clone();
        match snap.apply(&mut self.store) {
            Ok(inv) => {
                self.undo.push(inv);
                if self.undo.len() > UNDO_LIMIT {
                    self.undo.remove(0);
                }
                self.status = format!("Redid: {label}");
                self.after_history();
            }
            Err(e) => self.status = format!("Could not redo {label}: {e}"),
        }
    }

    fn after_history(&mut self) {
        self.mark_store_changed();
        self.flush_store();
        self.rescan();
    }

    // ---- file actions -----------------------------------------------------------------------

    fn valid_name(name: &str) -> Result<String, String> {
        let n = name.trim();
        if n.is_empty() {
            return Err("Type a name first.".into());
        }
        if n.chars().any(|c| "\\/:*?\"<>|".contains(c)) || n == "." || n == ".." || n.starts_with('.') {
            return Err("Names cannot contain \\ / : * ? \" < > | or start with a dot.".into());
        }
        Ok(n.to_string())
    }

    pub fn create_file(&mut self, folder: &str, name: &str, category: Option<&str>) -> Result<String, String> {
        let mut n = Self::valid_name(name)?;
        if !n.contains('.') {
            n.push_str(".txt");
        }
        let abs = self.mounts.abs_of(folder).join(&n);
        let rel = self.mounts.rel_of(&abs).ok_or("That folder is not connected.")?;
        let key = self.mounts.key_of(&abs).unwrap_or_else(|| rel.clone());
        self.checkpoint(&format!("new file {n}"), &[abs.clone()]);
        if let Err(e) = model::create_file(&abs) {
            self.undo.pop();
            return Err(e.to_string());
        }
        if let Some(c) = category {
            self.store.set_category(&key, Some(c.to_string()));
            self.mark_store_changed();
        }
        self.selected = Some(rel.clone());
        self.rescan();
        self.status = format!("Created {n}");
        Ok(rel)
    }

    pub fn create_folder(&mut self, parent: &str, name: &str) -> Result<(), String> {
        let n = Self::valid_name(name)?;
        let abs = self.mounts.abs_of(parent).join(&n);
        if abs.exists() {
            return Err("A folder with that name already exists.".into());
        }
        self.checkpoint(&format!("new folder {n}"), &[]);
        if let Err(e) = std::fs::create_dir_all(&abs) {
            self.undo.pop();
            return Err(e.to_string());
        }
        self.note_dir(abs.clone());
        self.rescan();
        self.status = format!("Created folder {n}");
        Ok(())
    }

    // ---- renaming ---------------------------------------------------------------------------

    /// The files that would need link text changed, as (path before the change, path after, new text, encoding).
    fn link_edits(&self, rewrite: &mut dyn FnMut(&FileRec, &str) -> Option<String>, only: Option<&[usize]>, moved: &dyn Fn(&Path) -> PathBuf) -> Vec<(PathBuf, PathBuf, String, model::Enc)> {
        let mut out = Vec::new();
        let all: Vec<usize> = match only {
            Some(v) => v.to_vec(),
            None => (0..self.files.len()).collect(),
        };
        for j in all {
            let f = &self.files[j];
            if f.links.is_empty() {
                continue;
            }
            let Ok((text, enc)) = model::read_text(&f.abs) else { continue };
            if let Some(new) = model::rewrite_links(&text, &mut |t| rewrite(f, t)) {
                out.push((f.abs.clone(), moved(&f.abs), new, enc));
            }
        }
        out
    }

    fn write_edits(&mut self, edits: Vec<(PathBuf, PathBuf, String, model::Enc)>) -> usize {
        let mut failed = 0;
        for (_, now, text, enc) in edits {
            if model::write_text(&now, &text, enc).is_err() {
                failed += 1;
            }
        }
        failed
    }

    fn same_name_ignoring_case(a: &Path, b: &Path) -> bool {
        a != b && a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    }

    /// Rename a file (its extension stays unless you type it). Links in other files that point to it follow.
    pub fn rename_file(&mut self, rel: &str, new_name: &str) -> Result<(), String> {
        let i = self.index_of(rel).ok_or("That file is gone.")?;
        let f = self.files[i].clone();
        let mut n = Self::valid_name(new_name)?;
        if !n.to_lowercase().ends_with(&f.ext.to_lowercase()) || f.ext.is_empty() {
            n.push_str(&f.ext);
        }
        if n == f.name {
            return Ok(());
        }
        let new_abs = f.abs.with_file_name(&n);
        if new_abs.exists() && !Self::same_name_ignoring_case(&f.abs, &new_abs) {
            return Err(format!("“{n}” already exists in that folder."));
        }
        let new_rel = if f.folder.is_empty() { n.clone() } else { format!("{}/{}", f.folder, n) };
        let new_key = self.mounts.key_of(&new_abs).unwrap_or_else(|| new_rel.clone());
        let new_ext = model::ext_of(&n);
        let old_no = f.rel[..f.rel.len() - f.ext.len()].to_string();
        let new_no = new_rel[..new_rel.len() - new_ext.len()].to_string();
        let new_stem = n[..n.len() - new_ext.len()].to_string();
        let linkers: Vec<usize> = self.graph.inn[i].clone();
        let (old_name, old_stem) = (f.name.clone(), f.stem.clone());
        let edits = self.link_edits(
            &mut |_, t| {
                let k = model::norm_link(t);
                if k == model::norm_link(&old_no) {
                    Some(new_no.clone())
                } else if k == model::norm_link(&old_name) {
                    Some(n.clone())
                } else if k == model::norm_link(&old_stem) {
                    Some(new_stem.clone())
                } else {
                    None
                }
            },
            Some(&linkers),
            &|p| p.to_path_buf(),
        );
        let paths: Vec<PathBuf> = edits.iter().map(|e| e.0.clone()).collect();
        self.checkpoint(&format!("rename {} to {}", f.name, n), &paths);
        if let Err(e) = std::fs::rename(&f.abs, &new_abs) {
            self.undo.pop();
            return Err(e.to_string());
        }
        self.store.rekey(&f.key, &new_key);
        self.key_alias.insert(new_key, f.key.clone());
        self.note_move(f.abs.clone(), new_abs);
        let failed = self.write_edits(edits);
        self.mark_store_changed();
        self.selected = Some(new_rel);
        self.rescan();
        self.status = if failed == 0 { format!("Renamed {} to {}", f.name, n) } else { format!("Renamed {}, but {failed} link(s) could not be updated", f.name) };
        Ok(())
    }

    /// Rename a folder on disk. Links written with the folder's path in other files follow.
    pub fn rename_folder(&mut self, path: &str, new_name: &str) -> Result<(), String> {
        if self.mounts.is_base(path) {
            return Err("This is a connected folder: rename it in Explorer, then connect it again.".into());
        }
        let n = Self::valid_name(new_name)?;
        let old_name = path.rsplit('/').next().unwrap_or(path).to_string();
        if n == old_name {
            return Ok(());
        }
        let parent = path.rsplit_once('/').map(|x| x.0).unwrap_or("");
        let new_path = if parent.is_empty() { n.clone() } else { format!("{parent}/{n}") };
        let old_abs = self.mounts.abs_of(path);
        let new_abs = old_abs.with_file_name(&n);
        if new_abs.exists() && !Self::same_name_ignoring_case(&old_abs, &new_abs) {
            return Err(format!("“{n}” already exists there."));
        }
        let (Some(ok), Some(nk)) = (self.mounts.key_of(&old_abs), self.mounts.key_of(&new_abs)) else {
            return Err("That folder is not connected.".into());
        };
        let old_l = path.to_lowercase();
        let (oa, na) = (old_abs.clone(), new_abs.clone());
        let moved = move |p: &Path| match p.strip_prefix(&oa) {
            Ok(rest) => na.join(rest),
            Err(_) => p.to_path_buf(),
        };
        let np = new_path.clone();
        let edits = self.link_edits(
            &mut |_, t| {
                let tt = t.replace('\\', "/");
                let head = tt.get(..path.len())?;
                (head.to_lowercase() == old_l && (tt.len() == path.len() || tt[path.len()..].starts_with('/'))).then(|| format!("{np}{}", &tt[path.len()..]))
            },
            None,
            &moved,
        );
        let paths: Vec<PathBuf> = edits.iter().map(|e| e.0.clone()).collect();
        self.checkpoint(&format!("rename folder {old_name} to {n}"), &paths);
        for f in self.files.iter().filter(|f| f.rel == path || f.rel.starts_with(&format!("{path}/"))) {
            let tail = &f.key[ok.len().min(f.key.len())..];
            self.key_alias.insert(format!("{nk}{tail}"), f.key.clone());
        }
        if let Err(e) = std::fs::rename(&old_abs, &new_abs) {
            self.undo.pop();
            return Err(e.to_string());
        }
        self.store.rekey(&ok, &nk);
        self.store.rekey_folder(path, &new_path);
        self.note_move(old_abs, new_abs);
        let failed = self.write_edits(edits);
        self.mark_store_changed();
        let remap = |s: &String| -> Option<String> {
            if s == path {
                Some(new_path.clone())
            } else {
                s.strip_prefix(&format!("{path}/")).map(|r| format!("{new_path}/{r}"))
            }
        };
        self.filters.folder = self.filters.folder.as_ref().and_then(remap);
        self.sel_folder = self.sel_folder.as_ref().map(|s| remap(s).unwrap_or_else(|| s.clone()));
        self.selected = self.selected.as_ref().map(|s| remap(s).unwrap_or_else(|| s.clone()));
        self.rescan();
        self.status = if failed == 0 { format!("Renamed folder {old_name} to {n}") } else { format!("Renamed folder {old_name}, but {failed} link(s) could not be updated") };
        Ok(())
    }

    /// Rename a tag everywhere (naming it after an existing tag merges them).
    pub fn rename_tag(&mut self, old: &str, new_name: &str) -> Result<(), String> {
        let n = model::clean_tag(new_name);
        if n.is_empty() {
            return Err("Type a name first.".into());
        }
        if n == old {
            return Ok(());
        }
        self.checkpoint(&format!("rename tag #{old} to #{n}"), &[]);
        self.store.rename_tag(old, &n);
        for t in self.filters.tags.iter_mut() {
            if t == old {
                *t = n.clone();
            }
        }
        self.filters.tags.dedup();
        self.mark_store_changed();
        self.status = format!("Renamed tag #{old} to #{n}");
        Ok(())
    }

    pub fn delete_tag(&mut self, tag: &str) {
        self.checkpoint(&format!("delete tag #{tag}"), &[]);
        self.store.delete_tag(tag);
        self.filters.tags.retain(|t| t != tag);
        self.mark_store_changed();
        self.status = format!("Deleted tag #{tag}. Ctrl+Z brings it back.");
    }

    pub fn delete_category(&mut self, path: &str) {
        self.checkpoint(&format!("delete category {path}"), &[]);
        self.store.delete_category(path);
        self.filters.categories.retain(|c| !(c == path || c.starts_with(&format!("{path}/"))));
        self.mark_store_changed();
        self.status = format!("Deleted category {path}. Ctrl+Z brings it back.");
    }

    /// Rename a category (its sub-categories, files and color follow).
    pub fn rename_category_to(&mut self, path: &str, new_name: &str) -> Result<(), String> {
        let n = new_name.trim().replace('/', "-");
        if n.is_empty() {
            return Err("Type a name first.".into());
        }
        let old_name = path.rsplit('/').next().unwrap_or(path).to_string();
        if n == old_name {
            return Ok(());
        }
        let parent = path.rsplit_once('/').map(|x| x.0).unwrap_or("");
        let new_path = if parent.is_empty() { n.clone() } else { format!("{parent}/{n}") };
        // naming it after an existing category merges the two
        self.checkpoint(&format!("rename category {old_name} to {n}"), &[]);
        self.store.rename_category(path, &new_path);
        self.mark_store_changed();
        let remap = |s: &String| -> Option<String> {
            if s == path {
                Some(new_path.clone())
            } else {
                s.strip_prefix(&format!("{path}/")).map(|r| format!("{new_path}/{r}"))
            }
        };
        self.filters.categories = self.filters.categories.iter().map(|c| remap(c).unwrap_or_else(|| c.clone())).collect();
        self.status = format!("Renamed category {old_name} to {n}");
        Ok(())
    }

    pub fn delete_file(&mut self, rel: &str) {
        let Some(i) = self.index_of(rel) else { return };
        let f = self.files[i].clone();
        self.checkpoint(&format!("delete {}", f.name), &[f.abs.clone()]);
        match model::recycle(&f.abs) {
            Ok(()) => {
                self.store.forget(&f.key);
                self.mark_store_changed();
                if self.selected.as_deref() == Some(rel) {
                    self.selected = None;
                }
                self.rescan();
                self.status = format!("Moved {} to the Recycle Bin", f.name);
            }
            Err(e) => {
                self.undo.pop();
                self.status = format!("Could not delete {}: {e}", f.name);
            }
        }
    }

    /// Links this app wrote at the top of a file.
    pub fn block_links(&self, i: usize) -> Vec<String> {
        model::split_link_block(&self.files[i].head).0
    }

    pub fn add_link(&mut self, src: usize, dst: usize) {
        if src == dst {
            return;
        }
        if self.graph.out[src].contains(&dst) {
            self.status = "Those files are already linked.".into();
            return;
        }
        let (s, d) = (self.files[src].clone(), self.files[dst].clone());
        let target = model::link_text_for(&d, &self.files);
        let res = model::read_text(&s.abs).and_then(|(text, enc)| {
            let mut links = model::split_link_block(&text).0;
            links.push(target.clone());
            self.checkpoint(&format!("link {} to {}", s.stem, d.stem), &[s.abs.clone()]);
            model::write_text(&s.abs, &model::with_link_block(&text, &links), enc)
        });
        match res {
            Ok(()) => {
                self.rescan();
                self.status = format!("Linked {} to {}", s.stem, d.stem);
            }
            Err(e) => {
                if self.undo.last().is_some_and(|u| u.files.first().is_some_and(|f| f.0 == s.abs)) {
                    self.undo.pop();
                }
                self.status = format!("Could not write the link into {}: {e}", s.name);
            }
        }
    }

    // ---- moving things around in the cloud view --------------------------------------------

    /// Move a file into a cloud: another folder (folder clouds) or another category (category clouds).
    /// `target` is the cloud's folder or category path ("" = root / uncategorized).
    pub fn move_file_to_cloud(&mut self, rel: &str, target: &str) {
        let mode = self.cfg.group_by;
        self.move_file_as(rel, target, mode)
    }

    /// Same, but the kind of move is given: the List view always moves real files between real folders.
    pub fn move_file_as(&mut self, rel: &str, target: &str, mode: GroupBy) {
        let Some(i) = self.index_of(rel) else { return };
        let f = self.files[i].clone();
        match mode {
            GroupBy::Category => {
                let new = if target.is_empty() { None } else { Some(target.to_string()) };
                let cur = self.store.meta(&f.key).and_then(|m| m.category.clone());
                if cur == new {
                    return;
                }
                self.checkpoint(&format!("move {} to {}", f.name, if target.is_empty() { "Uncategorized" } else { target }), &[]);
                self.store.set_category(&f.key, new);
                self.mark_store_changed();
                self.status = format!("Moved {} to {}", f.name, if target.is_empty() { "Uncategorized" } else { target });
            }
            GroupBy::Folder => self.request_move(&[(rel.to_string(), false)], target),
        }
    }

    /// Does the actual disk move of one file, under `new_name` in the target folder.
    fn move_file_exec(&mut self, rel: &str, target: &str, new_name: &str) {
        let Some(i) = self.index_of(rel) else { return };
        let f = self.files[i].clone();
        let to = self.mounts.abs_of(target).join(new_name);
        let (Some(new_key), Some(new_rel)) = (self.mounts.key_of(&to), self.mounts.rel_of(&to)) else {
            self.status = "That folder is not connected.".into();
            return;
        };
        self.checkpoint(&format!("move {}", f.name), &[]);
        match model::move_path(&f.abs, &to) {
            Ok(()) => {
                self.store.rekey(&f.key, &new_key);
                self.key_alias.insert(new_key.clone(), f.key.clone());
                self.note_move(f.abs.clone(), to);
                self.mark_store_changed();
                self.selected = Some(new_rel);
                self.rescan();
                self.status = format!("Moved {} to {}", f.name, if target.is_empty() { "(root)" } else { target });
            }
            Err(e) => {
                self.undo.pop();
                self.status = format!("Could not move {}: {e}", f.name);
            }
        }
    }

    /// Move a whole cloud into another one (`target` = "" for the top level).
    pub fn move_cloud(&mut self, path: &str, target: &str) {
        let mode = self.cfg.group_by;
        self.move_cloud_as(path, target, mode)
    }

    pub fn move_cloud_as(&mut self, path: &str, target: &str, mode: GroupBy) {
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        match mode {
            GroupBy::Category => {
                let new = if target.is_empty() { name.clone() } else { format!("{target}/{name}") };
                if new == path {
                    return;
                }
                self.checkpoint(&format!("move category {name}"), &[]);
                for c in self.derived.cats.clone() {
                    if let Some(tail) = c.strip_prefix(path).filter(|t| t.is_empty() || t.starts_with('/')) {
                        self.group_alias.insert(format!("c:{new}{tail}"), format!("c:{c}"));
                    }
                }
                self.store.rename_category(path, &new);
                self.mark_store_changed();
                self.filters.categories.retain(|c| c != path);
                self.status = format!("Moved category {name} into {}", if target.is_empty() { "the top level" } else { target });
            }
            GroupBy::Folder => self.request_move(&[(path.to_string(), true)], target),
        }
    }

    /// Does the actual disk move of one folder, under `new_name` in the target folder.
    fn move_folder_exec(&mut self, path: &str, target: &str, new_name: &str) {
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        let old_abs = self.mounts.abs_of(path);
        let new_abs = self.mounts.abs_of(target).join(new_name);
        if new_abs == old_abs {
            return;
        }
        if new_abs.starts_with(&old_abs) {
            self.status = "A folder cannot go inside itself.".into();
            return;
        }
        let (Some(ok), Some(nk), Some(nr)) = (self.mounts.key_of(&old_abs), self.mounts.key_of(&new_abs), self.mounts.rel_of(&new_abs)) else {
            self.status = "That folder is not connected.".into();
            return;
        };
        self.checkpoint(&format!("move folder {name}"), &[]);
        match model::move_path(&old_abs, &new_abs) {
            Ok(()) => {
                for f in self.files.iter().filter(|f| f.rel == path || f.rel.starts_with(&format!("{path}/"))) {
                    let tail = &f.key[ok.len().min(f.key.len())..];
                    self.key_alias.insert(format!("{nk}{tail}"), f.key.clone());
                }
                self.alias_dirs(path, &nr);
                self.store.rekey(&ok, &nk);
                self.store.rekey_folder(path, &nr);
                self.note_move(old_abs, new_abs);
                self.mark_store_changed();
                self.filters.folder = None;
                self.rescan();
                self.status = format!("Moved folder {name} into {}", if target.is_empty() { "the root" } else { target });
            }
            Err(e) => {
                self.undo.pop();
                self.status = format!("Could not move {name}: {e}");
            }
        }
    }

    /// Move files and folders into a real folder. A name that is already taken there gets the next free number
    /// ("Notes (2).txt"); when that happens the person is asked to confirm first.
    pub fn request_move(&mut self, items: &[(String, bool)], target: &str) {
        let tdir = self.mounts.abs_of(target);
        let mut taken: std::collections::HashSet<String> = std::fs::read_dir(&tdir)
            .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().to_lowercase())).collect())
            .unwrap_or_default();
        let mut plans: Vec<MovePlan> = Vec::new();
        for (rel, is_folder) in items {
            let parent = rel.rsplit_once('/').map(|x| x.0).unwrap_or("");
            let abs = self.mounts.abs_of(rel);
            let old_name = if *is_folder { rel.rsplit('/').next().unwrap_or(rel).to_string() } else {
                match self.index_of(rel) { Some(i) => self.files[i].name.clone(), None => continue }
            };
            if parent == target && !self.mounts.is_base(rel) {
                continue; // already there
            }
            if *is_folder && (self.mounts.is_base(rel) || tdir.starts_with(&abs)) {
                self.status = "A folder cannot go inside itself.".into();
                continue;
            }
            let new_name = unique_name(&old_name, *is_folder, &taken);
            taken.insert(new_name.to_lowercase());
            plans.push(MovePlan { rel: rel.clone(), is_folder: *is_folder, target: target.to_string(), old_name, new_name });
        }
        if plans.is_empty() {
            return;
        }
        if plans.iter().any(|p| p.old_name != p.new_name) {
            self.dialog = Some(Dialog::ConfirmMove { plans });
        } else {
            self.execute_plans(&plans);
        }
    }

    pub fn execute_plans(&mut self, plans: &[MovePlan]) {
        let before = self.undo.len();
        for p in plans {
            if p.is_folder {
                self.move_folder_exec(&p.rel, &p.target, &p.new_name);
            } else {
                self.move_file_exec(&p.rel, &p.target, &p.new_name);
            }
        }
        if plans.len() > 1 {
            self.merge_undo_since(before, &format!("move {} items", plans.len()));
            self.status = format!("Moved {} items to {}", plans.len(), if plans[0].target.is_empty() { "(root)" } else { &plans[0].target });
        }
        self.list_sel.clear();
    }

    /// Fold the undo steps made since `from` into one, so a batch is undone in a single Ctrl+Z.
    pub fn merge_undo_since(&mut self, from: usize, label: &str) {
        if self.undo.len() > from + 1 {
            let extra: Vec<Snap> = self.undo.split_off(from + 1);
            let first = &mut self.undo[from];
            for e in extra {
                first.moves.extend(e.moves);
                first.dirs.extend(e.dirs);
                first.files.extend(e.files);
            }
        }
        if let Some(f) = self.undo.get_mut(from) {
            f.label = label.to_string();
        }
    }

    pub fn move_files_as(&mut self, rels: &[String], target: &str, mode: GroupBy) {
        match mode {
            GroupBy::Folder => {
                let items: Vec<(String, bool)> = rels.iter().map(|r| (r.clone(), false)).collect();
                self.request_move(&items, target);
            }
            GroupBy::Category => {
                let before = self.undo.len();
                for r in rels {
                    self.move_file_as(r, target, mode);
                }
                self.merge_undo_since(before, &format!("move {} files", rels.len()));
                self.list_sel.clear();
                self.status = format!("Moved {} files to {}", rels.len(), if target.is_empty() { "Uncategorized" } else { target });
            }
        }
    }

    pub fn delete_files(&mut self, rels: &[String]) {
        let before = self.undo.len();
        for r in rels {
            self.delete_file(r);
        }
        self.merge_undo_since(before, &format!("delete {} files", rels.len()));
        self.list_sel.clear();
        self.status = format!("Moved {} files to the Recycle Bin. Ctrl+Z brings them back.", rels.len());
    }

    /// Delete a folder; everything inside moves up into its parent folder (names that clash get a number).
    pub fn delete_folder(&mut self, path: &str) {
        let abs = self.mounts.abs_of(path);
        let Some(parent) = abs.parent().map(Path::to_path_buf) else { return };
        if self.mounts.is_base(path) || self.mounts.key_of(&parent).is_none() {
            self.status = "That is a connected folder: remove it from the Folders panel instead.".into();
            return;
        }
        let entries: Vec<PathBuf> = match std::fs::read_dir(&abs) {
            Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
            Err(e) => {
                self.status = format!("Could not read the folder: {e}");
                return;
            }
        };
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        self.checkpoint(&format!("delete folder {name}"), &[]);
        for from in entries {
            let Some(fname) = from.file_name().map(|n| n.to_os_string()) else { continue };
            let mut to = parent.join(&fname);
            if to.exists() {
                let (stem, ext) = if from.is_dir() {
                    (fname.to_string_lossy().to_string(), String::new())
                } else {
                    let p = Path::new(&fname);
                    (p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default())
                };
                let mut n = 2;
                loop {
                    to = parent.join(format!("{stem} ({n}){ext}"));
                    if !to.exists() {
                        break;
                    }
                    n += 1;
                }
            }
            let (Some(ok), Some(nk)) = (self.mounts.key_of(&from), self.mounts.key_of(&to)) else { continue };
            if let Err(e) = model::move_path(&from, &to) {
                self.status = format!("Stopped: could not move {}: {e}", fname.to_string_lossy());
                self.rescan();
                return;
            }
            for f in self.files.iter().filter(|f| f.abs == from || f.abs.starts_with(&from)) {
                if let Ok(rest) = f.abs.strip_prefix(&from) {
                    if let Some(k) = self.mounts.key_of(&to.join(rest)) {
                        self.key_alias.insert(k, f.key.clone());
                    }
                }
            }
            self.store.rekey(&ok, &nk);
            if from.is_dir() {
                if let (Some(or), Some(nr)) = (self.mounts.rel_of(&from), self.mounts.rel_of(&to)) {
                    self.store.rekey_folder(&or, &nr);
                }
            }
            self.note_move(from, to);
        }
        match std::fs::remove_dir(&abs) {
            Ok(()) => {
                if let Some(s) = self.undo.last_mut() {
                    s.dirs.push((abs, true));
                }
                self.store.set_color(&format!("folder:{path}"), None);
                self.filters.folder = None;
                self.sel_folder = None;
                self.mark_store_changed();
                self.rescan();
                self.status = format!("Deleted folder {name}; its contents moved up. Ctrl+Z brings it back.");
            }
            Err(e) => {
                self.mark_store_changed();
                self.rescan();
                self.status = format!("Moved the contents but could not remove the folder: {e}");
            }
        }
    }

    /// Remove a link that sits in the top block of a file.
    pub fn remove_link(&mut self, src: usize, target: &str) {
        let s = self.files[src].clone();
        let res = model::read_text(&s.abs).and_then(|(text, enc)| {
            let mut links = model::split_link_block(&text).0;
            links.retain(|l| l != target);
            self.checkpoint(&format!("unlink {} from {}", target, s.stem), &[s.abs.clone()]);
            model::write_text(&s.abs, &model::with_link_block(&text, &links), enc)
        });
        match res {
            Ok(()) => {
                self.rescan();
                self.status = format!("Removed link to {target}");
            }
            Err(e) => self.status = format!("Could not edit {}: {e}", s.name),
        }
    }
}

/// Windows folder picker without extra dependencies (PowerShell's FolderBrowserDialog).
#[cfg(windows)]
fn pick_folder() -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    let script = "Add-Type -AssemblyName System.Windows.Forms; \
                  $f = New-Object System.Windows.Forms.FolderBrowserDialog; \
                  $f.Description = 'Choose your notes folder'; \
                  if ($f.ShowDialog() -eq 'OK') { [Console]::Out.Write($f.SelectedPath) }";
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-STA", "-Command", script])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(PathBuf::from(s)) }
}

#[cfg(not(windows))]
fn pick_folder() -> Option<PathBuf> {
    None
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(debug_assertions)]
        if std::env::var("TXTDECK_SHOT_WINDOW").is_ok() && !self.shot_dialog_done && self.dock.is_some() {
            self.shot_dialog_done = true;
            self.dock_cmds.push(ui::DockCmd::NewWindow(ui::Tab::Details, Some(egui::pos2(700.0, 200.0))));
            self.dock_cmds.push(ui::DockCmd::NewWindow(ui::Tab::Folders, Some(egui::pos2(100.0, 100.0))));
        }
        #[cfg(debug_assertions)]
        if std::env::var("TXTDECK_SHOT_DIALOG").as_deref() == Ok("interp") && self.dialog.is_none() && !self.shot_dialog_done {
            self.shot_dialog_done = true;
            self.dialog = Some(Dialog::Interp);
        }
        #[cfg(debug_assertions)]
        if let Ok(path) = std::env::var("TXTDECK_TEST_DELETE_FOLDER") {
            if !self.files.is_empty() && !self.shot_dialog_done {
                self.shot_dialog_done = true;
                self.delete_folder(&path);
                log::info!("TEST delete_folder: {}", self.status);
                eprintln!("TEST delete_folder: {}", self.status);
                if std::env::var("TXTDECK_TEST_UNDO").is_ok() {
                    self.undo();
                    eprintln!("TEST undo: {}", self.status);
                }
            }
        }
        #[cfg(debug_assertions)]
        if let Ok(rel) = std::env::var("TXTDECK_SELECT") {
            if self.selected.is_none() && !self.files.is_empty() {
                self.selected = Some(rel);
            }
        }
        #[cfg(debug_assertions)]
        if let Ok(spec) = std::env::var("TXTDECK_TEST_MOVE") {
            // items (comma-separated, folders end in '/') | target
            if !self.files.is_empty() && !self.shot_dialog_done {
                self.shot_dialog_done = true;
                let (items, target) = spec.split_once('|').unwrap_or((&spec, ""));
                let items: Vec<(String, bool)> = items.split(',').map(|i| (i.trim_end_matches('/').to_string(), i.ends_with('/'))).collect();
                self.request_move(&items, target);
                if let Some(Dialog::ConfirmMove { plans }) = self.dialog.take() {
                    for p in &plans {
                        eprintln!("TEST plan: {} -> {}", p.old_name, p.new_name);
                    }
                    self.execute_plans(&plans);
                }
                eprintln!("TEST move: {} (undo depth {})", self.status, self.undo.len());
                if std::env::var("TXTDECK_TEST_UNDO").is_ok() {
                    self.undo();
                    eprintln!("TEST undo: {}", self.status);
                }
            }
        }
        #[cfg(debug_assertions)]
        if !self.shot_dialog_done && self.dialog.is_none() {
            match std::env::var("TXTDECK_SHOT_DIALOG").as_deref() {
                Ok("themes") => {
                    self.shot_dialog_done = true;
                    self.dialog = Some(Dialog::Themes { msg: String::new(), import_path: String::new() });
                }
                Ok("deltag") => {
                    self.shot_dialog_done = true;
                    self.dialog = Some(Dialog::TypeToDelete { kind: RenameKind::Tag, target: "rust".into(), typed: "rus".into() });
                }
                _ => {}
            }
        }
        self.poll_worker();
        let picked = self.picker.as_ref().and_then(|(add, rx)| rx.try_recv().ok().map(|r| (*add, r)));
        if let Some((add, res)) = picked {
            self.picker = None;
            if let Some(p) = res {
                if add { self.add_mount(p) } else { self.set_root(p, false) }
            }
        }
        // a dropped folder becomes the main folder, or is connected as an extra one
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if let Some(p) = dropped.into_iter().next() {
            let dir = if p.is_dir() { Some(p) } else { p.parent().map(Path::to_path_buf) };
            if let Some(d) = dir {
                if self.root.is_none() { self.set_root(d, false) } else { self.add_mount(d) }
            }
        }
        // periodic rescan (the watcher usually catches everything; this is the safety net)
        if self.cfg.rescan_mins > 0 && self.root.is_some() {
            let every = Duration::from_secs(self.cfg.rescan_mins as u64 * 60);
            if self.last_scan.elapsed() >= every {
                self.rescan();
            }
            ctx.request_repaint_after(every.saturating_sub(self.last_scan.elapsed()).max(Duration::from_secs(1)));
        }
        // after "send to back", return to a normal window the moment the user brings it forward
        if self.sent_back && ctx.input(|i| i.viewport().focused == Some(true)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
            self.sent_back = false;
        }
        if self.dirty {
            self.derived = Arc::new(derive(&self.files, &self.dirs, &self.graph, &self.mounts, &self.store, &self.cfg, &self.filters, Some(&self.derived)));
            self.dirty = false;
        }
        if self.store_dirty && self.last_save.elapsed() > Duration::from_millis(400) {
            self.flush_store();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui::draw(self, ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_store();
        self.save_config();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = ui::theme_of(&self.cfg.active_theme()).bg;
        [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
    }
}

/// Writes warnings and errors (ours and eframe's) to `txtdeck.log` next to the settings file,
/// so that a window that misbehaves leaves a trace even in the release build.
struct FileLog(std::sync::Mutex<std::fs::File>);

impl log::Log for FileLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn || m.target().starts_with("txtdeck")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            use std::io::Write;
            if let Ok(mut f) = self.0.lock() {
                let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let _ = writeln!(f, "[{t}] {} {}: {}", r.level(), r.target(), r.args());
            }
        }
    }
    fn flush(&self) {}
}

fn init_log() {
    let path = config_path().with_file_name("txtdeck.log");
    if std::fs::metadata(&path).map(|m| m.len() > 200_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        if log::set_boxed_logger(Box::new(FileLog(std::sync::Mutex::new(f)))).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
            log::info!(target: "txtdeck", "started, version {}", env!("CARGO_PKG_VERSION"));
        }
    }
}

fn main() -> eframe::Result {
    init_log();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TxtDeck")
            .with_icon(egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 })
            .with_inner_size([1320.0, 840.0])
            .with_min_inner_size([780.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native("TxtDeck", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

pub fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[cfg(test)]
mod filter_tests {
    #[test]
    fn unique_names_are_numbered() {
        use std::collections::HashSet;
        let t: HashSet<String> = ["a.txt", "a (2).txt", "dir", "dir (2)", "noext", "x.tar.gz"].iter().map(|s| s.to_string()).collect();
        assert_eq!(crate::unique_name("b.txt", false, &t), "b.txt");
        assert_eq!(crate::unique_name("A.txt", false, &t), "A (3).txt");
        assert_eq!(crate::unique_name("dir", true, &t), "dir (3)");
        assert_eq!(crate::unique_name("noext", false, &t), "noext (2)");
        assert_eq!(crate::unique_name("x.tar.gz", false, &t), "x.tar (2).gz");
        assert_eq!(crate::unique_name("v1.2", true, &t), "v1.2");
    }

    use super::*;

    #[test]
    fn filters_select_several_tags_and_categories() {
        let mut f = Filters::default();
        f.toggle_tag("a");
        f.toggle_tag("b");
        f.toggle_category("Work");
        f.toggle_category("Home");
        assert!(f.has_tag("a") && f.has_tag("b") && f.has_category("Work") && f.has_category("Home"));
        f.toggle_tag("a");
        f.toggle_category("Work");
        assert!(!f.has_tag("a") && f.has_tag("b") && !f.has_category("Work") && f.has_category("Home"));
    }
}

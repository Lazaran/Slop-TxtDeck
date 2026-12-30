#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cloud;
mod model;
mod ui;

use eframe::egui::{self, Color32};
use model::{Editor, FileRec, Graph, Store};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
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
    pub after_open: AfterOpen,
    pub editor: Editor,
    pub dark: bool,
    pub view: View,
    pub group_by: GroupBy,
    pub sort_key: SortKey,
    pub sort_desc: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            root: None,
            after_open: AfterOpen::Stay,
            editor: Editor::System,
            dark: true,
            view: View::Cards,
            group_by: GroupBy::Folder,
            sort_key: SortKey::Modified,
            sort_desc: true,
        }
    }
}

/// Settings live next to the exe when that folder is writable (portable), else in the user's profile.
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
    /// True once every file's content has been read.
    pub done: bool,
    pub ms: u64,
}

fn spawn_worker(root: PathBuf, ctx: egui::Context) -> (Sender<Cmd>, Receiver<Snapshot>) {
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
            // wait until the folder has been quiet for a moment (editors write in bursts)
            loop {
                match cmd_rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(_) => continue,
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            let t0 = Instant::now();
            let walked: Vec<_> = model::walk(&root)
                .into_iter()
                .filter(|w| rejected.get(&w.rel) != Some(&(w.size, w.mtime)))
                .collect();
            let mut next: HashMap<String, Arc<FileRec>> = HashMap::new();
            let mut todo = Vec::new();
            for w in &walked {
                match cache.get(&w.rel) {
                    Some(c) if c.loaded && c.size == w.size && c.mtime == w.mtime => {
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
                let _ = snap_tx.send(Snapshot { files, done, ms: t0.elapsed().as_millis() as u64 });
                ctx.request_repaint();
            };
            send(collect(&next), todo.is_empty(), t0);
            let total = todo.len();
            for (n, chunk) in todo.chunks(120).enumerate() {
                for w in chunk {
                    match model::load(&root, w) {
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

fn start_watcher(root: &Path, tx: Sender<Cmd>) -> Option<RecommendedWatcher> {
    let base = root.to_path_buf();
    let mut w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(ev) = res else {
            let _ = tx.send(Cmd::Scan);
            return;
        };
        if matches!(ev.kind, EventKind::Access(_)) {
            return;
        }
        let relevant = ev.paths.iter().any(|p| {
            let rel = p.strip_prefix(&base).unwrap_or(p);
            !rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        });
        if relevant {
            let _ = tx.send(Cmd::Scan);
        }
    })
    .ok()?;
    w.watch(root, RecursiveMode::Recursive).ok()?;
    Some(w)
}

// ---------------------------------------------------------------------------------------------
// Derived data (everything the screens need, recomputed when something changes)
// ---------------------------------------------------------------------------------------------

pub struct Derived {
    /// Files shown as cards (filters applied, sorted).
    pub cards: Vec<usize>,
    /// Passes folder + category + search filters.
    pub visible: Vec<bool>,
    /// Has the lit tag (true for everything when no tag is lit).
    pub lit: Vec<bool>,
    pub cat_of: Vec<Option<usize>>,
    /// (folder path, files inside including sub-folders)
    pub folders: Vec<(String, usize)>,
    pub tags: Vec<(String, usize)>,
    pub group_of: Vec<usize>,
    pub group_names: Vec<String>,
    pub layout: cloud::Layout,
    pub activity: [u32; 30],
    pub max_size: u64,
    pub now: i64,
}

pub fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[derive(Default)]
pub struct Filters {
    pub search: String,
    pub folder: Option<String>,
    pub category: Option<String>,
    pub tag: Option<String>,
}

pub fn derive(files: &[Arc<FileRec>], store: &Store, cfg: &Config, f: &Filters) -> Derived {
    let now = now_secs();
    let n = files.len();
    let cat_of: Vec<Option<usize>> = files
        .iter()
        .map(|x| {
            store
                .meta(&x.rel)
                .and_then(|m| m.category.as_ref())
                .and_then(|c| store.categories.iter().position(|s| s == c))
        })
        .collect();

    let terms: Vec<String> = f.search.to_lowercase().split_whitespace().map(str::to_string).collect();
    let mut visible = vec![true; n];
    let mut lit = vec![true; n];
    for (i, x) in files.iter().enumerate() {
        let meta = store.meta(&x.rel);
        if let Some(fo) = &f.folder {
            if !(x.folder == *fo || x.folder.starts_with(&format!("{fo}/"))) {
                visible[i] = false;
            }
        }
        if let Some(c) = &f.category {
            if meta.and_then(|m| m.category.as_ref()) != Some(c) {
                visible[i] = false;
            }
        }
        if let Some(t) = &f.tag {
            lit[i] = meta.map(|m| m.tags.contains(t)).unwrap_or(false);
        }
        if visible[i] && !terms.is_empty() {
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
            visible[i] = terms.iter().all(|t| hay.contains(t.as_str()) || x.lower.contains(t.as_str()));
        }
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
    let (group_of, group_names): (Vec<usize>, Vec<String>) = match cfg.group_by {
        GroupBy::Folder => {
            let mut names: Vec<String> = files.iter().map(|x| x.folder.clone()).collect();
            names.sort();
            names.dedup();
            let idx: HashMap<&str, usize> = names.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
            let g: Vec<usize> = files.iter().map(|x| idx[x.folder.as_str()]).collect();
            let shown = names.iter().map(|s| if s.is_empty() { "(root)".to_string() } else { s.clone() }).collect();
            (g, shown)
        }
        GroupBy::Category => {
            let mut names: Vec<String> = store.categories.clone();
            names.push("Uncategorized".into());
            let g: Vec<usize> = cat_of.iter().map(|c| c.unwrap_or(names.len() - 1)).collect();
            // drop empty groups, keep order
            let mut used: Vec<bool> = vec![false; names.len()];
            for &i in &g {
                used[i] = true;
            }
            let remap: Vec<usize> = used
                .iter()
                .scan(0usize, |acc, &u| {
                    let r = *acc;
                    if u {
                        *acc += 1;
                    }
                    Some(r)
                })
                .collect();
            let kept: Vec<String> = names.iter().zip(&used).filter(|(_, u)| **u).map(|(s, _)| s.clone()).collect();
            (g.iter().map(|&i| remap[i]).collect::<Vec<usize>>(), kept)
        }
    };
    let layout = cloud::layout(&group_of, group_names.len());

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
        lit,
        cat_of,
        folders: fc.into_iter().collect(),
        tags: store.all_tags(),
        group_of,
        group_names,
        layout,
        activity,
        max_size: files.iter().map(|x| x.size).max().unwrap_or(1).max(1),
        now,
    }
}

// ---------------------------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------------------------

pub struct App {
    pub cfg: Config,
    pub cfg_path: PathBuf,
    pub root: Option<PathBuf>,
    pub files: Arc<Vec<Arc<FileRec>>>,
    pub graph: Arc<Graph>,
    pub store: Store,
    pub store_dirty: bool,
    pub last_save: Instant,
    pub derived: Arc<Derived>,
    pub dirty: bool,
    pub filters: Filters,
    pub selected: Option<String>,
    pub cam: cloud::Camera,
    pub status: String,
    pub scan_done: bool,
    pub scan_ms: u64,
    pub worker: Option<(Sender<Cmd>, Receiver<Snapshot>)>,
    pub watcher: Option<RecommendedWatcher>,
    pub sent_back: bool,
    pub root_input: String,
    pub new_tag: String,
    pub new_cat: String,
    pub focus_search: bool,
    pub show_all_tags: bool,
    pub picker: Option<Receiver<Option<PathBuf>>>,
    pub ctx: egui::Context,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> App {
        let cfg_path = config_path();
        let cfg: Config = std::fs::read(&cfg_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        ui::setup_fonts(&cc.egui_ctx);
        ui::apply_theme(&cc.egui_ctx, cfg.dark);
        let args: Vec<String> = std::env::args().skip(1).collect();
        let start = args
            .first()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| cfg.root.as_ref().map(PathBuf::from).filter(|p| p.is_dir()));
        let mut app = App {
            cfg,
            cfg_path,
            root: None,
            files: Arc::new(Vec::new()),
            graph: Arc::new(Graph::default()),
            store: Store::default(),
            store_dirty: false,
            last_save: Instant::now(),
            derived: Arc::new(derive(&[], &Store::default(), &Config::default(), &Filters::default())),
            dirty: false,
            filters: Filters::default(),
            selected: None,
            cam: cloud::Camera::default(),
            status: String::new(),
            scan_done: false,
            scan_ms: 0,
            worker: None,
            watcher: None,
            sent_back: false,
            root_input: String::new(),
            new_tag: String::new(),
            new_cat: String::new(),
            focus_search: false,
            show_all_tags: false,
            picker: None,
            ctx: cc.egui_ctx.clone(),
        };
        if let Some(p) = start {
            app.set_root(p);
        }
        app
    }

    pub fn save_config(&self) {
        if let Ok(json) = serde_json::to_vec_pretty(&self.cfg) {
            let _ = std::fs::write(&self.cfg_path, json);
        }
    }

    pub fn set_root(&mut self, path: PathBuf) {
        self.flush_store();
        self.watcher = None;
        self.worker = None;
        self.store = Store::load(&path);
        self.files = Arc::new(Vec::new());
        self.graph = Arc::new(Graph::default());
        self.filters = Filters::default();
        self.selected = None;
        self.scan_done = false;
        self.cfg.root = Some(path.to_string_lossy().to_string());
        self.root_input = path.to_string_lossy().to_string();
        self.save_config();
        let (tx, rx) = spawn_worker(path.clone(), self.ctx.clone());
        self.watcher = start_watcher(&path, tx.clone());
        if self.watcher.is_none() {
            self.status = "Could not watch the folder for changes; use Rescan.".into();
        }
        self.worker = Some((tx, rx));
        self.root = Some(path);
        self.dirty = true;
    }

    pub fn rescan(&self) {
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

    pub fn open_selected(&mut self, ctx: &egui::Context) {
        let (Some(i), Some(root)) = (self.sel_index(), self.root.clone()) else { return };
        let path = root.join(&self.files[i].rel);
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

    pub fn browse(&mut self) {
        if self.picker.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(pick_folder());
            ctx.request_repaint();
        });
        self.picker = Some(rx);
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
        self.poll_worker();
        if let Some(rx) = &self.picker {
            if let Ok(res) = rx.try_recv() {
                self.picker = None;
                if let Some(p) = res {
                    self.set_root(p);
                }
            }
        }
        // a dropped folder becomes the root
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if let Some(p) = dropped.into_iter().next() {
            let dir = if p.is_dir() { Some(p) } else { p.parent().map(Path::to_path_buf) };
            if let Some(d) = dir {
                self.set_root(d);
            }
        }
        // after "send to back", return to a normal window the moment the user brings it forward
        if self.sent_back && ctx.input(|i| i.viewport().focused == Some(true)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
            self.sent_back = false;
        }
        if self.dirty {
            self.derived = Arc::new(derive(&self.files, &self.store, &self.cfg, &self.filters));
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
        let c = ui::theme(self.cfg.dark).bg;
        [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TxtDeck")
            .with_inner_size([1320.0, 840.0])
            .with_min_inner_size([780.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native("TxtDeck", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

pub fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

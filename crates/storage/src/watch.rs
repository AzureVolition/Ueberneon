//! 项目目录的实时对账。
//!
//! 项目是磁盘上一个真实目录（`docs/decisions/0012`），用户会在 Finder、VS Code、
//! Obsidian 里改它。所以库必须追得上：
//!
//! * 外部**新增**一个 `.md` → 变成一条页面登记（概念由上层建，这里只管页面）；
//! * 外部**改名/搬家** → 同一份文件（front-matter 的 `id` 没变）换一个 `path`；
//! * 外部**删除** → 页面标 `missing`，**不删行也不删概念**：概念是身份，文件是位置。
//!
//! 三件事都收敛到 [`reconcile_project`] 一个纯函数上：它不 sleep、不依赖事件顺序，
//! 只做「磁盘 ⇄ 库」的一次全量对齐。watcher 只负责在事件安静下来之后调它一次。
//!
//! 自己发起的写入会触发事件，所以有一条抑制表（[`Suppress`]）：应用写文件前先
//! 登记路径，watcher 在窗口期内忽略同一个路径。没有它，一次改名会因为
//! 「新路径出现 + 旧路径消失」对账两轮。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use notify::{RecursiveMode, Watcher as _};
use ueberneon_domain::Project;

use crate::markdown;
use crate::store::Store;
use ueberneon_domain::WikiPage;

/// 事件安静多久之后对账一次。
const DEBOUNCE: Duration = Duration::from_millis(300);
/// 自己写过的路径，在这么久之内的事件一律忽略。
const SUPPRESS_WINDOW: Duration = Duration::from_millis(800);

// ── 抑制表 ────────────────────────────────────────────────────────────────

/// 应用自己写过的路径（防止 watcher 把自己的写入当成外部改动）。
#[derive(Default)]
pub struct Suppress {
    seen: Mutex<HashMap<PathBuf, Instant>>,
}

impl Suppress {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一次自己发起的写入。
    pub fn note(&self, path: impl Into<PathBuf>) {
        let Ok(mut seen) = self.seen.lock() else {
            return;
        };
        let now = Instant::now();
        // 顺手清掉过期的，免得表无限长。
        seen.retain(|_, at| now.duration_since(*at) < SUPPRESS_WINDOW);
        seen.insert(path.into(), now);
    }

    /// 这个路径最近是不是我们自己写的。
    pub fn recently_written(&self, path: &Path) -> bool {
        let Ok(seen) = self.seen.lock() else {
            return false;
        };
        seen.get(path)
            .is_some_and(|at| at.elapsed() < SUPPRESS_WINDOW)
    }
}

// ── 对账 ──────────────────────────────────────────────────────────────────

/// 一次对账改了什么。测试用它当断言，界面以后可以拿它决定要不要刷新。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ReconcileOutcome {
    /// 新增的页面数。
    pub added: usize,
    pub metadata: usize,
    /// 路径被追上的页面数（外部改名/搬家）。
    pub moved: usize,
    /// 被标成 `missing` 的页面数（外部删除）。
    pub missing: usize,
    /// 文件又回来了、从 `missing` 恢复的页面数。
    pub revived: usize,
}

impl ReconcileOutcome {
    pub fn touched(&self) -> bool {
        self.metadata + self.added + self.moved + self.missing + self.revived > 0
    }
}

/// 磁盘上的一个 `.md`。
struct DiskDoc {
    rel_path: String,
    id: Option<String>,
    title: String,
    /// frontmatter 里的摘要（`description:`）。它是权威，SQLite 那列是派生索引。
    description: Option<String>,
    english_name: Option<String>,
}

/// 把库对齐到磁盘。**只认路径和 front-matter 的 id，不读正文**。
///
/// 判定顺序很重要：
/// 1. 路径已经有登记 → 什么都不用做（内容变化不需要同步，正文本来就是文件）；
/// 2. 路径是新的，但 front-matter 的 `id` 命中一条**文件已经不在**的登记 → 这是改名/搬家；
/// 3. 都不命中 → 新增一条登记（`id` 用 front-matter 的，冲突就换新的）。
pub fn reconcile_project(store: &Store, project: &Project) -> Result<ReconcileOutcome> {
    let root = PathBuf::from(&project.root_path);
    if !root.is_dir() {
        return Ok(ReconcileOutcome::default());
    }
    let mut outcome = ReconcileOutcome::default();
    let disk = read_disk(&root)?;

    // 库里现有的登记（含 missing）：按路径与 id 各建一张索引。
    let existing = store.all_pages_for_project(&project.id)?;
    let mut by_path: HashMap<String, WikiPage> = existing
        .iter()
        .map(|page| (page.path.clone(), page.clone()))
        .collect();
    // 「文件已经不在磁盘上」的登记，按 id 索引：改名的旧行还没被标 missing，
    // 所以不能按 `status == "missing"` 筛，要按盘上有没有这个路径筛。
    let on_disk_now: Vec<&str> = disk.iter().map(|doc| doc.rel_path.as_str()).collect();
    let mut missing_by_id: HashMap<String, WikiPage> = existing
        .iter()
        .filter(|page| !on_disk_now.contains(&page.path.as_str()))
        .map(|page| (page.id.clone(), page.clone()))
        .collect();

    for doc in &disk {
        if by_path.contains_key(&doc.rel_path) {
            continue;
        }
        // 改名/搬家：文件不在了的那条登记，id 对得上就是同一份知识换了位置。
        if let Some(id) = doc.id.as_deref()
            && let Some(page) = missing_by_id.remove(id)
        {
            store.adopt_page_path(&page.id, &doc.rel_path)?;
            by_path.insert(doc.rel_path.clone(), page);
            outcome.moved += 1;
            continue;
        }
        let id = doc
            .id
            .clone()
            .filter(|id| match store.get_page(id) {
                Ok(None) => true,
                _ => false,
            })
            .unwrap_or_else(|| Store::next_id("page"));
        store.register_scanned_page(&project.id, &id, &doc.title, &doc.rel_path)?;
        store.index_file_fields(&id, doc.description.as_deref(), doc.english_name.as_deref())?;
        outcome.added += 1;
    }

    // 摘要（md 是权威）同步进 `concepts.description`：外部编辑器改了 md 也要跟上。
    for doc in &disk {
        let Some(page) = by_path.get(&doc.rel_path) else {
            continue;
        };
        let summary = store.sync_concept_description(page, doc.description.as_deref())?;
        let english = store.sync_english_name(page, doc.english_name.as_deref())?;
        let indexed = store.index_file_fields(
            &page.id,
            doc.description.as_deref(),
            doc.english_name.as_deref(),
        )?;
        if summary || english || indexed {
            outcome.metadata += 1;
        }
    }

    // 磁盘上已经没有的 → missing；之前 missing 但文件回来了 → active。
    let on_disk: Vec<&str> = disk.iter().map(|doc| doc.rel_path.as_str()).collect();
    for page in &existing {
        // 同一次扫描中已按 id 换过路径，旧快照的路径此时自然不存在。
        let present =
            on_disk.contains(&page.path.as_str()) || !missing_by_id.contains_key(&page.id);
        match (page.status.as_str(), present) {
            ("active", false) => {
                store.set_page_status(&page.id, "missing")?;
                outcome.missing += 1;
            }
            ("missing", true) => {
                store.set_page_status(&page.id, "active")?;
                outcome.revived += 1;
            }
            _ => {}
        }
    }
    Ok(outcome)
}

fn read_disk(root: &Path) -> Result<Vec<DiskDoc>> {
    let mut out = Vec::new();
    for abs in markdown_files_under(root) {
        let Ok(rel) = abs.strip_prefix(root) else {
            continue;
        };
        let rel_path = rel.to_string_lossy().to_string();
        let raw = markdown::read_page(&abs)?;
        let (front, _) = markdown::split_frontmatter(&raw);
        let title = front
            .and_then(|f| markdown::frontmatter_field(f, "title"))
            .or_else(|| {
                rel.file_stem()
                    .and_then(|stem| stem.to_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "未命名".to_string());
        out.push(DiskDoc {
            rel_path,
            id: front.and_then(|f| markdown::frontmatter_field(f, "id")),
            description: front.and_then(|f| markdown::frontmatter_field(f, "description")),
            english_name: front.and_then(|f| markdown::frontmatter_field(f, "english_name")),
            title,
        });
    }
    Ok(out)
}

fn markdown_files_under(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if name.ends_with(".swp") || name.ends_with(".swo") {
                continue;
            }
            if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

// ── watcher ───────────────────────────────────────────────────────────────

/// 一组项目的 watcher。`Drop` 时停掉后台线程。
pub struct ProjectWatch {
    stop: Arc<AtomicBool>,
    // 持有它才能保证底层线程活着；Drop 时先停这个再 join。
    watcher: Option<notify::RecommendedWatcher>,
    worker: Option<std::thread::JoinHandle<()>>,
    suppress: Arc<Suppress>,
}

impl ProjectWatch {
    /// 起一个 watcher，盯着这些项目的根目录。
    pub fn start(store: Arc<Store>, projects: Vec<Project>) -> Result<Self> {
        Self::start_with_listener(store, projects, |_| {})
    }

    pub fn start_with_listener(
        store: Arc<Store>,
        projects: Vec<Project>,
        changed: impl Fn(&str) + Send + 'static,
    ) -> Result<Self> {
        let suppress = Arc::new(Suppress::new());
        let (tx, rx) = std::sync::mpsc::channel::<PathBuf>();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else {
                    return;
                };
                for path in event.paths {
                    let _ = tx.send(path);
                }
            })?;

        // macOS 上 /tmp 是 /private/tmp 的软链：事件里的路径是规范化之后的，
        // 库里存的是用户写的那个。匹配表用规范化路径，否则 starts_with 全落空。
        let roots: Vec<(PathBuf, String)> = projects
            .into_iter()
            .map(|project| {
                let raw = PathBuf::from(&project.root_path);
                let canonical = std::fs::canonicalize(&raw).unwrap_or(raw);
                (canonical, project.id)
            })
            .collect();
        for (root, _) in &roots {
            if root.is_dir() {
                // 目录都起不来的项目不该拖垮启动：下次有事件再说。
                let _ = watcher.watch(root, RecursiveMode::Recursive);
            }
        }

        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker_suppress = Arc::clone(&suppress);
        let roots_for_worker = roots.clone();
        let worker = std::thread::Builder::new()
            .name("project-watch".into())
            .spawn(move || {
                debounce_loop(
                    store,
                    roots_for_worker,
                    rx,
                    worker_stop,
                    worker_suppress,
                    changed,
                );
            })?;

        Ok(Self {
            stop,
            watcher: Some(watcher),
            worker: Some(worker),
            suppress,
        })
    }

    /// 应用要自己写文件时先登记：这之后 [`SUPPRESS_WINDOW`] 内同一路径的事件会被忽略。
    pub fn suppress(&self) -> &Suppress {
        &self.suppress
    }
}

impl Drop for ProjectWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // 先放掉 watcher：它断了事件源，工作线程的 recv 才会走到超时退出。
        self.watcher.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// 收事件、去抖、对账。
///
/// 去抖规则：收到第一个事件后再等 [`DEBOUNCE`] 没有新事件，才把这一批路径涉及的
/// 项目各对账一次；否则继续攒。一次保存往往产生 2~4 个事件，逐个对账纯属浪费。
fn debounce_loop(
    store: Arc<Store>,
    roots: Vec<(PathBuf, String)>,
    rx: std::sync::mpsc::Receiver<PathBuf>,
    stop: Arc<AtomicBool>,
    suppress: Arc<Suppress>,
    changed: impl Fn(&str),
) {
    while !stop.load(Ordering::SeqCst) {
        let Ok(first) = rx.recv_timeout(Duration::from_millis(200)) else {
            continue;
        };
        let mut touched_roots: Vec<PathBuf> = Vec::new();
        let mut pending = Some(first);
        while let Some(path) = pending.take() {
            if !suppress.recently_written(&path)
                && let Some(root) = root_of(&path, &roots)
                && !touched_roots.contains(&root)
            {
                touched_roots.push(root);
            }
            match rx.recv_timeout(DEBOUNCE) {
                Ok(next) => pending = Some(next),
                Err(_) => break,
            }
            if stop.load(Ordering::SeqCst) {
                return;
            }
        }

        for root in touched_roots {
            let Some((_, project_id)) = roots.iter().find(|(dir, _)| *dir == root) else {
                continue;
            };
            let Ok(Some(project)) = store.get_project(project_id) else {
                continue;
            };
            if let Ok(outcome) = reconcile_project(&store, &project) {
                changed(project_id);
                if !outcome.touched() {
                    continue;
                }
                tracing::debug!(
                    project = %project.name,
                    added = outcome.added,
                    moved = outcome.moved,
                    missing = outcome.missing,
                    revived = outcome.revived,
                    "项目目录变了，库已对齐"
                );
            }
        }
    }
}

/// 这个路径落在哪个项目根下（最长前缀优先：项目根可以嵌套）。
fn root_of(path: &Path, roots: &[(PathBuf, String)]) -> Option<PathBuf> {
    roots
        .iter()
        .map(|(root, _)| root)
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn project_fixture(label: &str) -> (Arc<Store>, Project, PathBuf, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("ueberneon-watch-{label}-{}", Store::next_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = crate::filesystem::Workspace::open(&dir).unwrap();
        let store = Arc::new(Store::open(ws).unwrap());
        let root = dir.join("vault");
        std::fs::create_dir_all(&root).unwrap();
        let project = store
            .create_project(label, &root.to_string_lossy())
            .unwrap();
        (store, project, root, dir)
    }

    fn write_doc(root: &Path, rel: &str, id: &str, title: &str, body: &str) -> PathBuf {
        let abs = root.join(rel);
        std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
        std::fs::write(
            &abs,
            format!("---\nid: {id}\ntitle: {title}\n---\n\n{body}\n"),
        )
        .unwrap();
        abs
    }

    #[test]
    fn a_file_dropped_into_the_project_becomes_a_page() {
        let (store, project, root, dir) = project_fixture("drop");
        write_doc(&root, "math/拓扑/基本群.md", "keep-me", "基本群", "正文");

        let outcome = reconcile_project(&store, &project).unwrap();
        assert_eq!(outcome.added, 1, "{outcome:?}");
        let pages = store.pages_for_project(&project.id).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].id, "keep-me", "front-matter 的 id 就是身份");
        assert_eq!(pages[0].path, "math/拓扑/基本群.md");

        // 再对一次账什么都不做（不重复登记）。
        let again = reconcile_project(&store, &project).unwrap();
        assert!(!again.touched(), "{again:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_external_rename_keeps_the_same_page() {
        let (store, project, root, dir) = project_fixture("rename");
        let old = write_doc(&root, "代数/伽罗瓦群.md", "pg-1", "伽罗瓦群", "正文");
        reconcile_project(&store, &project).unwrap();

        // Finder 里改名 + 换目录：内容与 front-matter 一起搬走，旧文件消失。
        std::fs::create_dir_all(root.join("拓扑")).unwrap();
        std::fs::rename(&old, root.join("拓扑/群.md")).unwrap();
        let outcome = reconcile_project(&store, &project).unwrap();
        assert_eq!(outcome.moved, 1, "{outcome:?}");
        assert_eq!(outcome.added, 0, "改名不是新增：{outcome:?}");

        let page = store.get_page("pg-1").unwrap().unwrap();
        assert_eq!(page.path, "拓扑/群.md");
        assert_eq!(outcome.missing, 0);
        assert_eq!(page.status, "active");
        assert_eq!(
            page.title, "伽罗瓦群",
            "标题来自 front-matter，不跟着文件名变"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_external_delete_marks_the_page_missing_and_keeps_the_link() {
        let (store, project, root, dir) = project_fixture("delete");
        let abs = write_doc(&root, "代数/伽罗瓦群.md", "pg-1", "伽罗瓦群", "正文");
        reconcile_project(&store, &project).unwrap();

        // 概念与页面的链接（page_concepts）——删文件不能把它带走。
        let concept = store.create_concept("伽罗瓦群", None).unwrap();
        store
            .link_page_concept("pg-1", &concept.id, "describes")
            .unwrap();

        std::fs::remove_file(&abs).unwrap();
        let outcome = reconcile_project(&store, &project).unwrap();
        assert_eq!(outcome.missing, 1, "{outcome:?}");

        let page = store.get_page("pg-1").unwrap().expect("行不许删");
        assert_eq!(page.status, "missing", "文件不在了，但身份还在");

        // 文件放回原处：`missing` 会回到 `active`，而且概念↔页面的链接还在
        // （`pages_for_concept` 只列 active，所以只能在恢复之后查）。
        write_doc(&root, "代数/伽罗瓦群.md", "pg-1", "伽罗瓦群", "正文");
        reconcile_project(&store, &project).unwrap();
        assert_eq!(store.get_page("pg-1").unwrap().unwrap().status, "active");
        let pages = store.pages_for_concept(&concept.id).unwrap();
        assert_eq!(pages.len(), 1, "概念与页面的链接不许被删");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_coming_back_revives_the_page() {
        let (store, project, root, dir) = project_fixture("revive");
        let abs = write_doc(&root, "代数/伽罗瓦群.md", "pg-1", "伽罗瓦群", "正文");
        reconcile_project(&store, &project).unwrap();
        let body = std::fs::read_to_string(&abs).unwrap();
        std::fs::remove_file(&abs).unwrap();
        reconcile_project(&store, &project).unwrap();
        assert_eq!(store.get_page("pg-1").unwrap().unwrap().status, "missing");

        std::fs::write(&abs, body).unwrap();
        let outcome = reconcile_project(&store, &project).unwrap();
        assert_eq!(outcome.revived, 1, "{outcome:?}");
        assert_eq!(store.get_page("pg-1").unwrap().unwrap().status, "active");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 应用自己的写入会被抑制，不会被当成「外部新增」再对账一轮。
    #[test]
    fn our_own_write_is_suppressed() {
        let suppress = Suppress::new();
        let path = PathBuf::from("/tmp/vault/代数/伽罗瓦群.md");
        assert!(!suppress.recently_written(&path));
        suppress.note(&path);
        assert!(suppress.recently_written(&path));
        assert!(
            !suppress.recently_written(Path::new("/tmp/vault/别的.md")),
            "只抑制自己写的那条路径"
        );
    }

    /// 项目根可以嵌套：最长前缀优先，事件落到更深的那个项目上。
    #[test]
    fn the_deepest_project_root_wins() {
        let roots = vec![
            (PathBuf::from("/vault"), "outer".to_string()),
            (PathBuf::from("/vault/inner"), "inner".to_string()),
        ];
        assert_eq!(
            root_of(Path::new("/vault/inner/a.md"), &roots),
            Some(PathBuf::from("/vault/inner"))
        );
        assert_eq!(
            root_of(Path::new("/vault/b.md"), &roots),
            Some(PathBuf::from("/vault"))
        );
        assert_eq!(root_of(Path::new("/elsewhere/c.md"), &roots), None);
    }

    /// 真的 watcher：往项目目录里丢一个文件，库要自己长出那条登记。
    #[test]
    fn the_watcher_picks_up_a_file_dropped_while_running() {
        let (store, project, root, dir) = project_fixture("live");
        let watch = ProjectWatch::start(Arc::clone(&store), vec![project.clone()]).unwrap();

        write_doc(&root, "代数/伽罗瓦群.md", "pg-live", "伽罗瓦群", "正文");

        let mut seen = false;
        for _ in 0..60 {
            if store.get_page("pg-live").unwrap().is_some() {
                seen = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(seen, "6 秒之内 watcher 应该已经把新文件收进库");
        drop(watch);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 自己写 `.swp` 草稿不能触发对账。
    ///
    /// 编辑中的每一段停顿都会写一次草稿，如果它被当成 `.md` 收进来，用户会看到
    /// 一堆「伽罗瓦群.md.swp」概念，而且每打一个字就来一次（D10 的另一半）。
    #[test]
    fn writing_a_swap_file_does_not_trigger_reconcile() {
        let (store, project, root, dir) = project_fixture("swap");
        let md = write_doc(&root, "代数/伽罗瓦群.md", "pg-swap", "伽罗瓦群", "正文");
        let watch = ProjectWatch::start(Arc::clone(&store), vec![project.clone()]).unwrap();
        // 先等正文被收进来，否则下面的「没变」说不清是忽略生效还是还没来得及跑。
        for _ in 0..60 {
            if store.get_page("pg-swap").unwrap().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let before = store.pages_for_project(&project.id).unwrap().len();

        // 模拟编辑：草稿与正文同目录，写很多次。
        for round in 0..3 {
            std::fs::write(
                crate::markdown::swap_path_for(&md),
                format!("---\nbase-mtime: {round}\n---\n改了一半\n"),
            )
            .unwrap();
            std::thread::sleep(Duration::from_millis(150));
        }

        let pages = store.pages_for_project(&project.id).unwrap();
        assert_eq!(pages.len(), before, "草稿不是页面：{pages:?}");
        assert!(
            !pages.iter().any(|page| page.path.contains(".swp")),
            "草稿被登记成了页面：{pages:?}"
        );
        drop(watch);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

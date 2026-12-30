//! Reports changes to files once they settle.

use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

const SETTLE: Duration = Duration::from_millis(80);
/// A file that never stops changing is still reported this often.
const LIMIT: Duration = Duration::from_millis(500);

/// Watches whole folders, because saving often replaces a file, which would end a watch on it.
pub struct Watcher {
    inner: Option<RecommendedWatcher>,
    folders: HashMap<PathBuf, usize>,
}

impl Watcher {
    pub fn new(changed: impl Fn(PathBuf) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let inner = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if let Ok(event) = event {
                if !event.kind.is_access() {
                    event.paths.into_iter().for_each(|p| drop(tx.send(p)));
                }
            }
        })
        .ok();
        std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                let started = Instant::now();
                let mut paths = vec![first];
                loop {
                    match rx.recv_timeout(SETTLE) {
                        Ok(path) if !paths.contains(&path) => paths.push(path),
                        Ok(_) => {}
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                    if started.elapsed() > LIMIT {
                        break;
                    }
                }
                paths.into_iter().for_each(&changed);
            }
        });
        Self { inner, folders: HashMap::new() }
    }

    pub fn add(&mut self, folder: &Path) {
        let count = self.folders.entry(folder.to_path_buf()).or_insert(0);
        *count += 1;
        if *count == 1 {
            if let Some(inner) = &mut self.inner {
                let _ = inner.watch(folder, RecursiveMode::NonRecursive);
            }
        }
    }

    pub fn remove(&mut self, folder: &Path) {
        if let Some(count) = self.folders.get_mut(folder) {
            *count -= 1;
            if *count == 0 {
                self.folders.remove(folder);
                if let Some(inner) = &mut self.inner {
                    let _ = inner.unwatch(folder);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_of_save_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        // macOS reports real paths, and its temporary folder is behind a link.
        let folder = if cfg!(unix) { dir.path().canonicalize().unwrap() } else { dir.path().to_path_buf() };
        let file = folder.join("plan.md");
        std::fs::write(&file, "one").unwrap();
        let (tx, rx) = mpsc::channel();
        let mut watcher = Watcher::new(move |p| tx.send(p).unwrap());
        watcher.add(dir.path());
        // Watching starts a moment later on macOS. The app looks at the file again to cover that.
        std::thread::sleep(Duration::from_millis(500));
        while rx.try_recv().is_ok() {}
        let reported = || {
            let mut wait = Duration::from_secs(5);
            let mut seen = Vec::new();
            while let Ok(p) = rx.recv_timeout(wait) {
                seen.push(p);
                wait = Duration::from_millis(400);
            }
            println!("{seen:?}");
            seen.iter().filter(|p| **p == file).count()
        };
        std::fs::write(&file, "two").unwrap();
        assert_eq!(reported(), 1, "in place");

        let temp = dir.path().join("plan.tmp");
        std::fs::write(&temp, "three").unwrap();
        std::fs::remove_file(&file).unwrap();
        std::fs::rename(&temp, &file).unwrap();
        assert_eq!(reported(), 1, "replaced");

        for i in 0..10 {
            std::fs::write(&file, format!("{i}")).unwrap();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(reported(), 1, "burst");
    }
}

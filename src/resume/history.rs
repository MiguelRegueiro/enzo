//! Recently watched is a view of resume records. Only RGB thumbnails are cached separately.
use super::{
    saved_media_identity::{MediaIdentity, normalized_local_path, system_time_millis},
    saved_playback_state::{ResumePlaybackState, ResumeRecord, stable_hash_hex},
    storage::{Durability, ResumeStore},
};
use serde::Deserialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Deserialize, Default)]
struct Index {
    entries: Vec<Entry>,
}

#[derive(Deserialize, Clone)]
pub(crate) struct Entry {
    pub path: PathBuf,
    pub position: u64,
    pub duration: Option<u64>,
    pub watched: bool,
    pub timestamp: u64,
    #[serde(skip)]
    pub image: Vec<u8>,
}
pub(super) const LIMIT: usize = 50;
pub(crate) const WIDTH: usize = 256;
pub(crate) const HEIGHT: usize = 144;
impl Entry {
    fn cache(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.rgb", key(&self.path)))
    }
    pub fn load_image(&self) -> Option<Vec<u8>> {
        let path = self.cache(&ResumeStore::default()?.dir);
        let size = WIDTH * HEIGHT * 3;
        if fs::metadata(&path).ok()?.len() != size as u64 {
            return None;
        }
        fs::read(path).ok().filter(|v| v.len() == size)
    }
}

fn key(path: &Path) -> String {
    stable_hash_hex(path.as_os_str().as_encoded_bytes())
}

pub(crate) fn list() -> io::Result<Vec<Entry>> {
    let Some(store) = ResumeStore::default() else {
        return Ok(vec![]);
    };
    migrate(&store)?;
    recent(&store)
}

pub(super) fn recent(store: &ResumeStore) -> io::Result<Vec<Entry>> {
    let mut entries = vec![];
    for file in store.record_files_newest_first()? {
        let Some(record) = store.read_record(&file.name)? else {
            continue;
        };
        let Some(path) = record.path.filter(|p| key(p) == file.name) else {
            continue;
        };
        let played = record
            .played_ms
            .or_else(|| system_time_millis(file.modified))
            .unwrap_or_default();
        entries.push((
            played,
            Entry {
                path,
                position: record.position.as_secs(),
                duration: record.media_duration_ms.map(|d| d / 1000),
                watched: record.watched,
                timestamp: played / 1000,
                image: vec![],
            },
        ));
    }
    entries.sort_by_key(|(played, _)| std::cmp::Reverse(*played));
    Ok(entries.into_iter().take(LIMIT).map(|(_, e)| e).collect())
}

// Import the short-lived separate index without replacing existing resume data.
pub(super) fn migrate(store: &ResumeStore) -> io::Result<()> {
    let Some(parent) = store.dir.parent() else {
        return Ok(());
    };
    let dir = parent.join("recent");
    let index = dir.join("index.toml");
    if !index.is_file() {
        return Ok(());
    }
    let old: Index = toml::from_str(&fs::read_to_string(&index)?).map_err(io::Error::other)?;
    for mut e in old.entries {
        if !e.path.is_absolute() {
            continue;
        }
        // The legacy cache used the original spelling, while resume records
        // use the resolved local path, including symlinked parent directories.
        let cache = e.cache(&dir);
        e.path = normalized_local_path(&e.path);
        let name = key(&e.path);
        let mut record = store.read_record(&name)?.unwrap_or_else(|| {
            let identity =
                MediaIdentity::for_media(&e.path, e.duration.map(Duration::from_secs), false, None);
            let mut record = ResumeRecord::from_state(&identity, ResumePlaybackState::new());
            record.watched = e.watched;
            record.played_ms = None;
            record
        });
        if record.played_ms.is_none() {
            record.path = Some(e.path.clone());
            record.played_ms = Some(e.timestamp.saturating_mul(1000));
            store.write_record(&name, &record, Durability::Final)?;
        }
        if cache.is_file() && !e.cache(&store.dir).exists() {
            let bytes = fs::read(&cache)?;
            if bytes.len() == WIDTH * HEIGHT * 3 {
                store.cache_thumbnail(&name, &bytes)?;
            }
            fs::remove_file(cache)?;
        }
    }
    fs::remove_file(index)?;
    Ok(())
}

pub(crate) fn remove(path: &Path) -> io::Result<()> {
    if let Some(store) = ResumeStore::default() {
        hide(&store, path)?;
    }
    Ok(())
}

pub(super) fn hide(store: &ResumeStore, path: &Path) -> io::Result<()> {
    // Prefer the exact entry shown on the Recently watched screen, even if its path has
    // since become a symlink. Resolve aliases when no exact record exists.
    let mut name = key(path);
    let mut record = store.read_record(&name)?;
    if record.is_none() {
        let resolved = normalized_local_path(path);
        if resolved != path {
            name = key(&resolved);
            record = store.read_record(&name)?;
        }
    }
    if let Some(mut record) = record {
        if record.position.is_zero() {
            return store.remove_record(&name);
        }
        record.path = None;
        store.write_record(&name, &record, Durability::Final)?;
        let cache = store.record_path(&format!("{name}.rgb"));
        if cache.exists() {
            fs::remove_file(cache)?;
        }
    }
    Ok(())
}

pub(crate) fn clear_legacy() -> io::Result<()> {
    if let Some(dir) =
        ResumeStore::default().and_then(|store| store.dir.parent().map(|p| p.join("recent")))
        && dir.exists()
    {
        let lock = fs::File::open(&dir)?;
        lock.lock()?;
        for item in fs::read_dir(dir)? {
            let path = item?.path();
            if path.file_name().is_some_and(|n| n == "index.toml")
                || path.extension().is_some_and(|x| x == "rgb" || x == "tmp")
            {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

pub(super) fn thumbnail(
    store: &ResumeStore,
    name: &str,
    frame: &[u8],
    w: usize,
    h: usize,
) -> io::Result<()> {
    let mut image = vec![0; WIDTH * HEIGHT * 3];
    let scale = (WIDTH as f64 / w as f64).min(HEIGHT as f64 / h as f64);
    let tw = (w as f64 * scale).round() as usize;
    let th = (h as f64 * scale).round() as usize;
    for y in 0..th {
        for x in 0..tw {
            let src = ((y * h / th) * w + x * w / tw) * 3;
            let dst = (((HEIGHT - th) / 2 + y) * WIDTH + (WIDTH - tw) / 2 + x) * 3;
            image[dst..dst + 3].copy_from_slice(&frame[src..src + 3]);
        }
    }

    store.cache_thumbnail(name, &image)
}

// Older records contain only a path hash. Use paths the folder playlist has
// already discovered, and preserve the original save time when adding a path.
pub(crate) fn recover_playlist(paths: &[PathBuf]) {
    let Some(store) = ResumeStore::default() else {
        return;
    };
    for path in paths {
        let Ok(path) = path.canonicalize() else {
            continue;
        };
        let name = key(&path);
        if let Ok(Some(mut record)) = store.read_record(&name)
            && record.played_ms.is_none()
            && record.path.is_none()
            && let Ok(modified) = store
                .record_path(&name)
                .metadata()
                .and_then(|m| m.modified())
            && let Some(played) = system_time_millis(modified)
        {
            let identity =
                MediaIdentity::for_media(&path, None, record.media_fingerprint.is_some(), None);
            if record.matches(&identity, true) {
                record.path = Some(path);
                record.played_ms = Some(played);
                let _ = store.write_record(&name, &record, Durability::Checkpoint);
            }
        }
    }
}

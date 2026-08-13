use crate::store::SessionStore;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::{collections::HashSet, path::PathBuf, sync::mpsc, thread, time::Duration};
use tauri::{AppHandle, Emitter};

pub fn start(app: AppHandle, store: SessionStore) {
    thread::Builder::new()
        .name("osu-session-monitor".to_string())
        .spawn(move || run_monitor(app, store))
        .expect("failed to start osu!lazer file monitor");
}

pub fn request_rescan(app: AppHandle, store: SessionStore) -> bool {
    if store.is_scanning() {
        return false;
    }
    thread::Builder::new()
        .name("osu-session-rescan".to_string())
        .spawn(move || {
            let _ = app.emit("scan-state", true);
            let result = store.scan_library();
            if let Err(error) = &result {
                let _ = app.emit("monitor-error", error.to_string());
            }
            let _ = app.emit("scan-state", false);
            let _ = app.emit("session-updated", ());
        })
        .is_ok()
}

fn run_monitor(app: AppHandle, store: SessionStore) {
    let (sender, receiver) = mpsc::channel::<notify::Result<Event>>();
    let mut watcher: RecommendedWatcher = match notify::recommended_watcher(move |event| {
        let _ = sender.send(event);
    }) {
        Ok(watcher) => watcher,
        Err(error) => {
            let _ = app.emit("monitor-error", error.to_string());
            return;
        }
    };

    if let Err(error) = watcher.watch(store.root(), RecursiveMode::Recursive) {
        let _ = app.emit("monitor-error", error.to_string());
        return;
    }

    let _ = app.emit("scan-state", true);
    if let Err(error) = store.scan_library() {
        let _ = app.emit("monitor-error", error.to_string());
    }
    let _ = app.emit("scan-state", false);
    let _ = app.emit("session-updated", ());

    while let Ok(event) = receiver.recv() {
        let event = match event {
            Ok(event) => event,
            Err(error) => {
                let _ = app.emit("monitor-error", error.to_string());
                continue;
            }
        };
        let paths: HashSet<PathBuf> = event.paths.into_iter().collect();
        if paths.is_empty() {
            continue;
        }
        thread::sleep(Duration::from_millis(300));
        let mut changed = false;
        for path in paths {
            match store.ingest_path(&path) {
                Ok(imported) => changed |= imported,
                Err(error) => {
                    // A file may still be in-flight. A later modify event or manual rescan retries it.
                    let _ = app.emit("monitor-error", error.to_string());
                }
            }
        }
        if changed {
            let _ = app.emit("session-updated", ());
        }
    }
}

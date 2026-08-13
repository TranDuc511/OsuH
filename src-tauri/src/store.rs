use crate::{
    analyzer::{analyze, AnalysisReport},
    beatmap::{parse_beatmap, ParsedBeatmap},
    replay::{parse_replay, ReplayInfo},
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};
use thiserror::Error;
use walkdir::WalkDir;

const RANKED_REPLAYS_VIEW_SQL: &str = "
    DROP VIEW IF EXISTS ranked_replays;
    CREATE VIEW ranked_replays AS
    SELECT r.*
    FROM replays r
    WHERE EXISTS (
        SELECT 1
        FROM official_scores os
        WHERE LOWER(os.beatmap_hash) = LOWER(r.beatmap_hash)
          AND LOWER(COALESCE(os.ranked_status, '')) IN ('ranked', 'approved')
    );";

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("Lỗi database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("Lỗi file: {0}")]
    Io(#[from] std::io::Error),
    #[error("Lỗi dữ liệu JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Không tìm thấy kho dữ liệu osu!lazer tại {0}")]
    MissingLazerStore(String),
    #[error("{0}")]
    Import(String),
}

#[derive(Clone)]
pub struct SessionStore {
    database_path: Arc<PathBuf>,
    lazer_files_root: Arc<PathBuf>,
    scanning: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StoredFileKind {
    Beatmap,
    Replay,
    Other,
}

#[derive(Clone, Debug, Serialize)]
pub struct MonitorStatus {
    pub root: String,
    pub active: bool,
    pub scanning: bool,
    pub beatmaps_cached: usize,
    pub replay_count: usize,
    pub recent_24h: usize,
    pub waiting_for_beatmap: usize,
    pub last_scan_ms: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct HistoryItem {
    pub id: String,
    pub played_at_ms: i64,
    pub imported_at_ms: i64,
    pub player_name: String,
    pub beatmap_hash: String,
    pub title: String,
    pub artist: String,
    pub difficulty_name: String,
    pub mod_names: Vec<String>,
    pub clock_rate: f64,
    pub total_score: i64,
    pub max_combo: i64,
    pub official_accuracy: f64,
    pub analysis_accuracy: Option<f64>,
    pub average_timing_error_ms: Option<f64>,
    pub unstable_rate: Option<f64>,
    pub average_aim_error: Option<f64>,
    pub miss: Option<i64>,
    pub status: String,
    pub error: Option<String>,
    pub attempt_count: usize,
    pub accuracy_delta: Option<f64>,
    pub timing_delta: Option<f64>,
    pub aim_delta: Option<f64>,
    pub miss_delta: Option<i64>,
    pub beatmap_cache_hit: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SessionDashboard {
    pub monitor: MonitorStatus,
    pub history: Vec<HistoryItem>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PerformanceMetrics {
    pub replay_count: usize,
    pub beatmap_count: usize,
    pub accuracy: Option<f64>,
    pub timing_error_ms: Option<f64>,
    pub unstable_rate: Option<f64>,
    pub aim_error: Option<f64>,
    pub miss_per_replay: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PerformanceDeltas {
    pub accuracy: Option<f64>,
    pub timing_error_ms: Option<f64>,
    pub unstable_rate: Option<f64>,
    pub aim_error: Option<f64>,
    pub miss_per_replay: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PerformanceTrendPoint {
    pub day: String,
    pub replay_count: usize,
    pub accuracy: Option<f64>,
    pub timing_error_ms: Option<f64>,
    pub unstable_rate: Option<f64>,
    pub aim_error: Option<f64>,
    pub miss_per_replay: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BeatmapPerformance {
    pub hash: String,
    pub title: String,
    pub artist: String,
    pub difficulty_name: String,
    pub replay_count: usize,
    pub average_accuracy: Option<f64>,
    pub best_accuracy: Option<f64>,
    pub latest_accuracy: Option<f64>,
    pub accuracy_change: Option<f64>,
    pub average_timing_error_ms: Option<f64>,
    pub average_aim_error: Option<f64>,
    pub miss_per_replay: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BeatmapOption {
    pub hash: String,
    pub title: String,
    pub artist: String,
    pub difficulty_name: String,
    pub replay_count: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct PerformanceDashboard {
    pub range_days: usize,
    pub beatmap_hash: Option<String>,
    pub current: PerformanceMetrics,
    pub deltas: PerformanceDeltas,
    pub trend: Vec<PerformanceTrendPoint>,
    pub beatmaps: Vec<BeatmapPerformance>,
    pub available_beatmaps: Vec<BeatmapOption>,
}

#[derive(Clone, Debug)]
struct PerformanceSample {
    played_at_ms: i64,
    day: String,
    beatmap_hash: String,
    title: String,
    artist: String,
    difficulty_name: String,
    mod_set: Vec<String>,
    clock_rate_key: i64,
    accuracy: Option<f64>,
    timing_error_ms: Option<f64>,
    unstable_rate: Option<f64>,
    aim_error: Option<f64>,
    miss: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct OfficialScoreData {
    pub score_id: String,
    pub user_id: i64,
    pub beatmap_hash: Option<String>,
    pub pp: Option<f64>,
    pub accuracy: Option<f64>,
    pub max_combo: Option<i64>,
    pub miss: Option<i64>,
    pub star_rating: Option<f64>,
    pub ranked_status: Option<String>,
    pub mods_json: String,
    pub played_at: Option<String>,
    pub raw_json: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OfficialScoreItem {
    pub score_id: String,
    pub artist: String,
    pub title: String,
    pub difficulty_name: String,
    pub pp: Option<f64>,
    pub accuracy: Option<f64>,
    pub max_combo: Option<i64>,
    pub miss: Option<i64>,
    pub star_rating: Option<f64>,
    pub ranked_status: Option<String>,
    pub played_at: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct OfficialDashboard {
    pub score_count: usize,
    pub official_pp: Option<f64>,
    pub average_pp: Option<f64>,
    pub best_pp: Option<f64>,
    pub average_accuracy: Option<f64>,
    pub average_star_rating: Option<f64>,
    pub average_miss: Option<f64>,
    pub scores: Vec<OfficialScoreItem>,
}

#[derive(Default)]
pub struct ScanOutcome {
    pub beatmaps_added: usize,
    pub replays_added: usize,
}

impl SessionStore {
    pub fn new(database_path: PathBuf, lazer_files_root: PathBuf) -> Result<Self, StoreError> {
        if !lazer_files_root.is_dir() {
            return Err(StoreError::MissingLazerStore(
                lazer_files_root.display().to_string(),
            ));
        }
        if let Some(parent) = database_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let store = Self {
            database_path: Arc::new(database_path),
            lazer_files_root: Arc::new(lazer_files_root),
            scanning: Arc::new(AtomicBool::new(false)),
        };
        store.initialize_schema()?;
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        self.lazer_files_root.as_ref()
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::Relaxed)
    }

    fn connect(&self) -> Result<Connection, StoreError> {
        let connection = Connection::open(self.database_path.as_ref())?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
        Ok(connection)
    }

    fn initialize_schema(&self) -> Result<(), StoreError> {
        let connection = self.connect()?;
        connection.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS beatmaps (
                hash TEXT PRIMARY KEY,
                source_path TEXT NOT NULL,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                difficulty_name TEXT NOT NULL,
                creator TEXT NOT NULL,
                circle_size REAL NOT NULL,
                overall_difficulty REAL NOT NULL,
                object_count INTEGER NOT NULL,
                parsed_json TEXT NOT NULL,
                cached_at_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS replays (
                id TEXT PRIMARY KEY,
                source_path TEXT NOT NULL,
                replay_hash TEXT NOT NULL,
                beatmap_hash TEXT NOT NULL,
                player_name TEXT NOT NULL,
                played_at_ms INTEGER NOT NULL,
                imported_at_ms INTEGER NOT NULL,
                game_version INTEGER NOT NULL,
                mods_json TEXT NOT NULL,
                mod_names_json TEXT NOT NULL,
                total_score INTEGER NOT NULL,
                max_combo INTEGER NOT NULL,
                official_accuracy REAL NOT NULL,
                count_300 INTEGER NOT NULL,
                count_100 INTEGER NOT NULL,
                count_50 INTEGER NOT NULL,
                count_miss INTEGER NOT NULL,
                metadata_json TEXT NOT NULL,
                status TEXT NOT NULL,
                error TEXT,
                analysis_accuracy REAL,
                average_timing_error_ms REAL,
                unstable_rate REAL,
                average_aim_error REAL,
                analysis_miss INTEGER,
                report_json TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_replays_played_at ON replays(played_at_ms DESC);
            CREATE INDEX IF NOT EXISTS idx_replays_beatmap ON replays(beatmap_hash, played_at_ms DESC);
            CREATE INDEX IF NOT EXISTS idx_replays_status_played_at ON replays(status, played_at_ms DESC);
            CREATE INDEX IF NOT EXISTS idx_replays_status_beatmap_played_at ON replays(status, beatmap_hash, played_at_ms DESC);
            CREATE TABLE IF NOT EXISTS official_scores (
                score_id TEXT PRIMARY KEY,
                user_id INTEGER NOT NULL,
                beatmap_hash TEXT,
                pp REAL,
                accuracy REAL,
                max_combo INTEGER,
                miss INTEGER,
                star_rating REAL,
                ranked_status TEXT,
                mods_json TEXT NOT NULL,
                played_at TEXT,
                raw_json TEXT NOT NULL,
                synced_at_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS app_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;
        ensure_column(
            &connection,
            "replays",
            "online_id",
            "INTEGER NOT NULL DEFAULT -1",
        )?;
        ensure_column(&connection, "replays", "official_score_id", "TEXT")?;
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_replays_online_id ON replays(online_id);
             CREATE INDEX IF NOT EXISTS idx_replays_official_score ON replays(official_score_id);
             UPDATE replays
             SET online_id = CASE
                 WHEN CAST(json_extract(metadata_json, '$.online_id') AS INTEGER) > 0
                     THEN CAST(json_extract(metadata_json, '$.online_id') AS INTEGER)
                 ELSE CAST(json_extract(metadata_json, '$.legacy_online_id') AS INTEGER)
             END
             WHERE online_id <= 0;
             UPDATE replays SET official_score_id=NULL WHERE official_score_id IS NOT NULL;",
        )?;
        connection.execute_batch(RANKED_REPLAYS_VIEW_SQL)?;
        Ok(())
    }

    pub fn scan_library(&self) -> Result<ScanOutcome, StoreError> {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return Ok(ScanOutcome::default());
        }
        let result = self.scan_library_inner();
        self.scanning.store(false, Ordering::SeqCst);
        match &result {
            Ok(_) => {
                self.set_meta("last_scan_ms", &now_ms().to_string())?;
                self.set_meta("last_error", "")?;
            }
            Err(error) => {
                let _ = self.set_meta("last_error", &error.to_string());
            }
        }
        result
    }

    fn scan_library_inner(&self) -> Result<ScanOutcome, StoreError> {
        let mut outcome = ScanOutcome::default();
        let previous_scan_ms = self
            .get_meta("last_scan_ms")?
            .and_then(|value| value.parse::<i64>().ok());
        for entry in WalkDir::new(self.root())
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            if let Some(previous_scan_ms) = previous_scan_ms {
                let modified_ms = entry
                    .metadata()
                    .ok()
                    .and_then(|metadata| metadata.modified().ok())
                    .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
                    .map(|duration| duration.as_millis() as i64)
                    .unwrap_or_default();
                if modified_ms <= previous_scan_ms {
                    continue;
                }
            }
            match classify_file(entry.path()).unwrap_or(StoredFileKind::Other) {
                StoredFileKind::Beatmap => {
                    if matches!(self.import_beatmap(entry.path()), Ok(true)) {
                        outcome.beatmaps_added += 1;
                    }
                }
                StoredFileKind::Replay => {
                    if matches!(self.import_replay(entry.path()), Ok(true)) {
                        outcome.replays_added += 1;
                    }
                }
                StoredFileKind::Other => {}
            }
        }
        self.retry_waiting_replays()?;
        Ok(outcome)
    }

    pub fn ingest_path(&self, path: &Path) -> Result<bool, StoreError> {
        if !path.is_file() {
            return Ok(false);
        }
        let changed = match classify_file(path)? {
            StoredFileKind::Beatmap => {
                let changed = self.import_beatmap(path)?;
                if changed {
                    self.retry_waiting_replays()?;
                }
                changed
            }
            StoredFileKind::Replay => self.import_replay(path)?,
            StoredFileKind::Other => false,
        };
        Ok(changed)
    }

    fn import_beatmap(&self, path: &Path) -> Result<bool, StoreError> {
        let parsed = parse_beatmap(&path.to_string_lossy())
            .map_err(|error| StoreError::Import(error.to_string()))?;
        let connection = self.connect()?;
        if connection
            .query_row(
                "SELECT 1 FROM beatmaps WHERE hash = ?1",
                [&parsed.info.hash],
                |_| Ok(()),
            )
            .optional()?
            .is_some()
        {
            return Ok(false);
        }
        let parsed_json = serde_json::to_string(&parsed)?;
        let changed = connection.execute(
            "INSERT OR IGNORE INTO beatmaps
             (hash, source_path, title, artist, difficulty_name, creator, circle_size, overall_difficulty, object_count, parsed_json, cached_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                parsed.info.hash,
                path.to_string_lossy(),
                parsed.info.title,
                parsed.info.artist,
                parsed.info.difficulty_name,
                parsed.info.creator,
                parsed.info.circle_size,
                parsed.info.overall_difficulty,
                parsed.info.object_count as i64,
                parsed_json,
                now_ms(),
            ],
        )?;
        Ok(changed > 0)
    }

    fn import_replay(&self, path: &Path) -> Result<bool, StoreError> {
        let id = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        if id.is_empty() {
            return Ok(false);
        }
        let connection = self.connect()?;
        if connection
            .query_row("SELECT 1 FROM replays WHERE id = ?1", [&id], |_| Ok(()))
            .optional()?
            .is_some()
        {
            return Ok(false);
        }
        drop(connection);

        let replay = parse_replay(&path.to_string_lossy())
            .map_err(|error| StoreError::Import(error.to_string()))?;
        let beatmap = self.cached_beatmap(&replay.info.beatmap_hash)?;
        let report = match beatmap {
            Some(beatmap) => Some(
                analyze(replay.clone(), beatmap)
                    .map_err(|error| StoreError::Import(error.to_string()))?,
            ),
            None => None,
        };
        self.insert_replay(&id, path, replay.info, report)?;
        Ok(true)
    }

    fn insert_replay(
        &self,
        id: &str,
        path: &Path,
        info: ReplayInfo,
        report: Option<AnalysisReport>,
    ) -> Result<(), StoreError> {
        let metadata_json = serde_json::to_string(&info)?;
        let mods_json = serde_json::to_string(&info.mods_json)?;
        let mod_names_json = serde_json::to_string(&info.mod_names)?;
        let official_accuracy = info.header_accuracy();
        let (status, error, accuracy, timing, unstable_rate, aim, miss, report_json) =
            if let Some(report) = report {
                let report_json = serde_json::to_string(&report)?;
                (
                    "analyzed",
                    None,
                    Some(report.summary.accuracy),
                    report.summary.average_timing_error_ms,
                    report.summary.unstable_rate,
                    report.summary.average_aim_error,
                    Some(report.summary.miss as i64),
                    Some(report_json),
                )
            } else {
                (
                    "waiting_beatmap",
                    Some("Chưa tìm thấy beatmap cùng hash trong kho lazer".to_string()),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                )
            };
        self.connect()?.execute(
            "INSERT OR IGNORE INTO replays
             (id, source_path, replay_hash, beatmap_hash, player_name, played_at_ms, imported_at_ms, game_version,
              mods_json, mod_names_json, total_score, max_combo, official_accuracy, count_300, count_100, count_50,
              count_miss, metadata_json, status, error, analysis_accuracy, average_timing_error_ms, unstable_rate,
              average_aim_error, analysis_miss, report_json, online_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                     ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27)",
            params![
                id,
                path.to_string_lossy(),
                info.replay_hash,
                info.beatmap_hash,
                info.player_name,
                info.played_at_ms,
                now_ms(),
                info.game_version,
                mods_json,
                mod_names_json,
                info.total_score,
                info.max_combo,
                official_accuracy,
                info.count_300,
                info.count_100,
                info.count_50,
                info.count_miss,
                metadata_json,
                status,
                error,
                accuracy,
                timing,
                unstable_rate,
                aim,
                miss,
                report_json,
                if info.online_id > 0 { info.online_id } else { info.legacy_online_id },
            ],
        )?;
        Ok(())
    }

    fn cached_beatmap(&self, hash: &str) -> Result<Option<ParsedBeatmap>, StoreError> {
        let json: Option<String> = self
            .connect()?
            .query_row(
                "SELECT parsed_json FROM beatmaps WHERE hash = ?1",
                [hash.to_lowercase()],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|value| serde_json::from_str(&value).map_err(StoreError::from))
            .transpose()
    }

    fn retry_waiting_replays(&self) -> Result<(), StoreError> {
        let connection = self.connect()?;
        let mut statement = connection.prepare(
            "SELECT id, source_path FROM replays WHERE status = 'waiting_beatmap' ORDER BY imported_at_ms",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        drop(connection);

        for (id, source_path) in rows {
            let replay = match parse_replay(&source_path) {
                Ok(replay) => replay,
                Err(error) => {
                    self.mark_replay_error(&id, &error.to_string())?;
                    continue;
                }
            };
            let Some(beatmap) = self.cached_beatmap(&replay.info.beatmap_hash)? else {
                continue;
            };
            match analyze(replay, beatmap) {
                Ok(report) => self.update_report(&id, &report)?,
                Err(error) => self.mark_replay_error(&id, &error.to_string())?,
            }
        }
        Ok(())
    }

    fn update_report(&self, id: &str, report: &AnalysisReport) -> Result<(), StoreError> {
        self.connect()?.execute(
            "UPDATE replays SET status='analyzed', error=NULL, analysis_accuracy=?2,
             average_timing_error_ms=?3, unstable_rate=?4, average_aim_error=?5,
             analysis_miss=?6, report_json=?7 WHERE id=?1",
            params![
                id,
                report.summary.accuracy,
                report.summary.average_timing_error_ms,
                report.summary.unstable_rate,
                report.summary.average_aim_error,
                report.summary.miss as i64,
                serde_json::to_string(report)?,
            ],
        )?;
        Ok(())
    }

    fn mark_replay_error(&self, id: &str, error: &str) -> Result<(), StoreError> {
        self.connect()?.execute(
            "UPDATE replays SET status='error', error=?2 WHERE id=?1",
            params![id, error],
        )?;
        Ok(())
    }

    pub fn dashboard(&self, limit: usize) -> Result<SessionDashboard, StoreError> {
        Ok(SessionDashboard {
            monitor: self.monitor_status()?,
            history: self.history(limit)?,
        })
    }

    pub fn monitor_status(&self) -> Result<MonitorStatus, StoreError> {
        let connection = self.connect()?;
        let beatmaps_cached = connection.query_row("SELECT COUNT(*) FROM beatmaps", [], |row| {
            row.get::<_, i64>(0)
        })? as usize;
        let replay_count =
            connection.query_row("SELECT COUNT(*) FROM ranked_replays", [], |row| {
                row.get::<_, i64>(0)
            })? as usize;
        let recent_24h = connection.query_row(
            "SELECT COUNT(*) FROM ranked_replays WHERE played_at_ms >= ?1",
            [now_ms() - 86_400_000],
            |row| row.get::<_, i64>(0),
        )? as usize;
        let waiting_for_beatmap = connection.query_row(
            "SELECT COUNT(*) FROM ranked_replays WHERE status='waiting_beatmap'",
            [],
            |row| row.get::<_, i64>(0),
        )? as usize;
        let last_scan_ms = self
            .get_meta("last_scan_ms")?
            .and_then(|value| value.parse().ok());
        let last_error = self
            .get_meta("last_error")?
            .filter(|value| !value.is_empty());
        Ok(MonitorStatus {
            root: self.root().display().to_string(),
            active: true,
            scanning: self.is_scanning(),
            beatmaps_cached,
            replay_count,
            recent_24h,
            waiting_for_beatmap,
            last_scan_ms,
            last_error,
        })
    }

    pub fn history(&self, limit: usize) -> Result<Vec<HistoryItem>, StoreError> {
        let connection = self.connect()?;
        let mut statement = connection.prepare(
            "SELECT r.id, r.played_at_ms, r.imported_at_ms, r.player_name, r.beatmap_hash,
                    COALESCE(b.title, 'Unknown beatmap'), COALESCE(b.artist, ''), COALESCE(b.difficulty_name, ''),
                    r.mod_names_json, COALESCE(json_extract(r.report_json, '$.clock_rate'), 1.0),
                    r.total_score, r.max_combo, r.official_accuracy, r.analysis_accuracy,
                    r.average_timing_error_ms, r.unstable_rate, r.average_aim_error, r.analysis_miss,
                    r.status, r.error, b.hash IS NOT NULL
             FROM ranked_replays r LEFT JOIN beatmaps b ON b.hash = r.beatmap_hash
             ORDER BY r.played_at_ms DESC LIMIT ?1",
        )?;
        let rows = statement
            .query_map([limit.min(500) as i64], |row| {
                Ok(HistoryItem {
                    id: row.get(0)?,
                    played_at_ms: row.get(1)?,
                    imported_at_ms: row.get(2)?,
                    player_name: row.get(3)?,
                    beatmap_hash: row.get(4)?,
                    title: row.get(5)?,
                    artist: row.get(6)?,
                    difficulty_name: row.get(7)?,
                    mod_names: serde_json::from_str(&row.get::<_, String>(8)?).unwrap_or_default(),
                    clock_rate: row.get(9)?,
                    total_score: row.get(10)?,
                    max_combo: row.get(11)?,
                    official_accuracy: row.get(12)?,
                    analysis_accuracy: row.get(13)?,
                    average_timing_error_ms: row.get(14)?,
                    unstable_rate: row.get(15)?,
                    average_aim_error: row.get(16)?,
                    miss: row.get(17)?,
                    status: row.get(18)?,
                    error: row.get(19)?,
                    attempt_count: 0,
                    accuracy_delta: None,
                    timing_delta: None,
                    aim_delta: None,
                    miss_delta: None,
                    beatmap_cache_hit: row.get(20)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);

        let mut output = Vec::with_capacity(rows.len());
        for mut item in rows {
            let current_mod_set = canonical_mod_set(&item.mod_names);
            let current_clock_rate = clock_rate_key(item.clock_rate);
            let mut attempts_statement = connection.prepare(
                "SELECT played_at_ms, mod_names_json,
                        COALESCE(json_extract(report_json, '$.clock_rate'), 1.0),
                        analysis_accuracy, average_timing_error_ms, average_aim_error, analysis_miss
                 FROM ranked_replays WHERE beatmap_hash=?1 AND status='analyzed'
                 ORDER BY played_at_ms DESC",
            )?;
            let attempts = attempts_statement
                .query_map([&item.beatmap_hash], |row| {
                    let mod_names: Vec<String> =
                        serde_json::from_str(&row.get::<_, String>(1)?).unwrap_or_default();
                    Ok((
                        row.get::<_, i64>(0)?,
                        canonical_mod_set(&mod_names),
                        clock_rate_key(row.get::<_, f64>(2)?),
                        row.get::<_, Option<f64>>(3)?,
                        row.get::<_, Option<f64>>(4)?,
                        row.get::<_, Option<f64>>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            item.attempt_count = attempts
                .iter()
                .filter(|attempt| attempt.1 == current_mod_set && attempt.2 == current_clock_rate)
                .count();
            let previous = attempts.iter().find(|attempt| {
                attempt.0 < item.played_at_ms
                    && attempt.1 == current_mod_set
                    && attempt.2 == current_clock_rate
            });
            if let Some((_, _, _, accuracy, timing, aim, miss)) = previous {
                item.accuracy_delta = delta(item.analysis_accuracy, *accuracy);
                item.timing_delta = delta(item.average_timing_error_ms, *timing);
                item.aim_delta = delta(item.average_aim_error, *aim);
                item.miss_delta = match (item.miss, *miss) {
                    (Some(current), Some(previous)) => Some(current - previous),
                    _ => None,
                };
            }
            output.push(item);
        }
        Ok(output)
    }

    pub fn performance(
        &self,
        range_days: usize,
        beatmap_hash: Option<String>,
    ) -> Result<PerformanceDashboard, StoreError> {
        let connection = self.connect()?;
        let range_days = match range_days {
            7 | 30 | 90 => range_days,
            _ => 0,
        };
        let current_start = if range_days == 0 {
            0
        } else {
            now_ms() - range_days as i64 * 86_400_000
        };
        let query_start = if range_days == 0 {
            0
        } else {
            current_start - range_days as i64 * 86_400_000
        };

        let mut statement = connection.prepare(
            "SELECT r.played_at_ms,
                    strftime('%Y-%m-%d', r.played_at_ms / 1000, 'unixepoch', 'localtime'),
                    r.beatmap_hash, COALESCE(b.title, 'Unknown beatmap'), COALESCE(b.artist, ''),
                    COALESCE(b.difficulty_name, ''), r.analysis_accuracy,
                    r.average_timing_error_ms, r.unstable_rate, r.average_aim_error,
                    CAST(r.analysis_miss AS REAL), r.mod_names_json,
                    COALESCE(json_extract(r.report_json, '$.clock_rate'), 1.0)
             FROM ranked_replays r LEFT JOIN beatmaps b ON b.hash=r.beatmap_hash
             WHERE r.status='analyzed' AND r.played_at_ms >= ?1
               AND (?2 IS NULL OR r.beatmap_hash=?2)
             ORDER BY r.played_at_ms ASC",
        )?;
        let samples = statement
            .query_map(params![query_start, beatmap_hash.as_deref()], |row| {
                Ok(PerformanceSample {
                    played_at_ms: row.get(0)?,
                    day: row.get(1)?,
                    beatmap_hash: row.get(2)?,
                    title: row.get(3)?,
                    artist: row.get(4)?,
                    difficulty_name: row.get(5)?,
                    mod_set: canonical_mod_set(
                        &serde_json::from_str::<Vec<String>>(&row.get::<_, String>(11)?)
                            .unwrap_or_default(),
                    ),
                    clock_rate_key: clock_rate_key(row.get(12)?),
                    accuracy: row.get(6)?,
                    timing_error_ms: row.get(7)?,
                    unstable_rate: row.get(8)?,
                    aim_error: row.get(9)?,
                    miss: row.get(10)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);

        let current_samples: Vec<_> = samples
            .iter()
            .filter(|sample| sample.played_at_ms >= current_start)
            .collect();
        let previous_samples: Vec<_> = if range_days == 0 {
            let midpoint = current_samples.len() / 2;
            current_samples[..midpoint].to_vec()
        } else {
            samples
                .iter()
                .filter(|sample| sample.played_at_ms < current_start)
                .collect()
        };
        let comparison_samples: Vec<_> = if range_days == 0 {
            current_samples[current_samples.len() / 2..].to_vec()
        } else {
            current_samples.clone()
        };

        let current = summarize_performance(&current_samples);
        let deltas = compare_performance(&comparison_samples, &previous_samples);

        let mut daily: BTreeMap<String, Vec<&PerformanceSample>> = BTreeMap::new();
        for sample in &current_samples {
            daily.entry(sample.day.clone()).or_default().push(sample);
        }
        let trend = daily
            .into_iter()
            .map(|(day, samples)| {
                let metrics = summarize_performance(&samples);
                PerformanceTrendPoint {
                    day,
                    replay_count: metrics.replay_count,
                    accuracy: metrics.accuracy,
                    timing_error_ms: metrics.timing_error_ms,
                    unstable_rate: metrics.unstable_rate,
                    aim_error: metrics.aim_error,
                    miss_per_replay: metrics.miss_per_replay,
                }
            })
            .collect();

        let mut grouped: HashMap<String, Vec<&PerformanceSample>> = HashMap::new();
        for sample in &current_samples {
            grouped
                .entry(sample.beatmap_hash.clone())
                .or_default()
                .push(sample);
        }
        let mut beatmaps: Vec<_> = grouped
            .into_iter()
            .map(|(hash, samples)| summarize_beatmap(hash, &samples))
            .collect();
        beatmaps.sort_by(|a, b| {
            b.accuracy_change
                .unwrap_or(f64::NEG_INFINITY)
                .total_cmp(&a.accuracy_change.unwrap_or(f64::NEG_INFINITY))
                .then_with(|| b.replay_count.cmp(&a.replay_count))
        });

        let mut beatmap_statement = connection.prepare(
            "SELECT r.beatmap_hash, COALESCE(b.title, 'Unknown beatmap'), COALESCE(b.artist, ''),
                    COALESCE(b.difficulty_name, ''), COUNT(*)
             FROM ranked_replays r LEFT JOIN beatmaps b ON b.hash=r.beatmap_hash
             WHERE r.status='analyzed'
             GROUP BY r.beatmap_hash
             ORDER BY MAX(r.played_at_ms) DESC",
        )?;
        let available_beatmaps = beatmap_statement
            .query_map([], |row| {
                Ok(BeatmapOption {
                    hash: row.get(0)?,
                    title: row.get(1)?,
                    artist: row.get(2)?,
                    difficulty_name: row.get(3)?,
                    replay_count: row.get::<_, i64>(4)? as usize,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(PerformanceDashboard {
            range_days,
            beatmap_hash,
            current,
            deltas,
            trend,
            beatmaps,
            available_beatmaps,
        })
    }

    pub fn save_official_config(&self, client_id: i64, user_id: i64) -> Result<(), StoreError> {
        self.set_meta("osu_api_client_id", &client_id.to_string())?;
        self.set_meta("osu_api_user_id", &user_id.to_string())
    }

    pub fn official_config(&self) -> Result<Option<(i64, i64)>, StoreError> {
        let client_id = self
            .get_meta("osu_api_client_id")?
            .and_then(|value| value.parse::<i64>().ok());
        let user_id = self
            .get_meta("osu_api_user_id")?
            .and_then(|value| value.parse::<i64>().ok());
        Ok(client_id.zip(user_id))
    }

    pub fn save_official_score(&self, score: OfficialScoreData) -> Result<usize, StoreError> {
        self.connect()?
            .execute(
                "INSERT INTO official_scores
             (score_id, user_id, beatmap_hash, pp, accuracy, max_combo, miss, star_rating,
              ranked_status, mods_json, played_at, raw_json, synced_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(score_id) DO UPDATE SET
                user_id=excluded.user_id, beatmap_hash=excluded.beatmap_hash, pp=excluded.pp,
                accuracy=excluded.accuracy, max_combo=excluded.max_combo, miss=excluded.miss,
                star_rating=excluded.star_rating, ranked_status=excluded.ranked_status,
                mods_json=excluded.mods_json, played_at=excluded.played_at,
                raw_json=excluded.raw_json, synced_at_ms=excluded.synced_at_ms",
                params![
                    &score.score_id,
                    score.user_id,
                    score.beatmap_hash,
                    score.pp,
                    score.accuracy,
                    score.max_combo,
                    score.miss,
                    score.star_rating,
                    score.ranked_status,
                    score.mods_json,
                    score.played_at,
                    score.raw_json,
                    now_ms(),
                ],
            )
            .map_err(StoreError::from)
    }

    pub fn official_score_count(&self) -> Result<usize, StoreError> {
        Ok(self.connect()?.query_row(
            "SELECT COUNT(*) FROM official_scores
                 WHERE LOWER(COALESCE(ranked_status, '')) IN ('ranked', 'approved')",
            [],
            |row| row.get::<_, i64>(0),
        )? as usize)
    }

    pub fn official_dashboard(&self, limit: usize) -> Result<OfficialDashboard, StoreError> {
        let connection = self.connect()?;
        let official_pp = self
            .get_meta("osu_api_profile_pp")?
            .and_then(|value| value.parse::<f64>().ok());
        let (score_count, average_pp, best_pp, average_accuracy, average_star_rating, average_miss) =
            connection.query_row(
                "SELECT COUNT(*), AVG(pp), MAX(pp), AVG(accuracy), AVG(star_rating), AVG(CAST(miss AS REAL))
                 FROM official_scores
                 WHERE LOWER(COALESCE(ranked_status, '')) IN ('ranked', 'approved')",
                [],
                |row| Ok((row.get::<_, i64>(0)? as usize, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
            )?;
        let mut statement = connection.prepare(
            "SELECT score_id,
                    COALESCE(json_extract(raw_json, '$.beatmapset.artist'), 'Unknown artist'),
                    COALESCE(json_extract(raw_json, '$.beatmapset.title'), 'Unknown title'),
                    COALESCE(json_extract(raw_json, '$.beatmap.version'), ''),
                    pp, accuracy, max_combo, miss, star_rating, ranked_status, played_at
             FROM official_scores
             WHERE LOWER(COALESCE(ranked_status, '')) IN ('ranked', 'approved')
             ORDER BY COALESCE(played_at, '') DESC LIMIT ?1",
        )?;
        let scores = statement
            .query_map([limit.min(500) as i64], |row| {
                Ok(OfficialScoreItem {
                    score_id: row.get(0)?,
                    artist: row.get(1)?,
                    title: row.get(2)?,
                    difficulty_name: row.get(3)?,
                    pp: row.get(4)?,
                    accuracy: row.get(5)?,
                    max_combo: row.get(6)?,
                    miss: row.get(7)?,
                    star_rating: row.get(8)?,
                    ranked_status: row.get(9)?,
                    played_at: row.get(10)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(OfficialDashboard {
            score_count,
            official_pp,
            average_pp,
            best_pp,
            average_accuracy,
            average_star_rating,
            average_miss,
            scores,
        })
    }

    pub fn set_official_sync_result(&self, error: Option<&str>) -> Result<(), StoreError> {
        self.set_meta("osu_api_last_sync_ms", &now_ms().to_string())?;
        self.set_meta("osu_api_last_error", error.unwrap_or(""))
    }

    pub fn save_official_profile_pp(&self, pp: f64) -> Result<(), StoreError> {
        self.set_meta("osu_api_profile_pp", &pp.to_string())
    }

    pub fn official_sync_meta(&self) -> Result<(Option<i64>, Option<String>), StoreError> {
        let last_sync = self
            .get_meta("osu_api_last_sync_ms")?
            .and_then(|value| value.parse().ok());
        let error = self
            .get_meta("osu_api_last_error")?
            .filter(|value| !value.is_empty());
        Ok((last_sync, error))
    }

    pub fn report(&self, id: &str) -> Result<Option<AnalysisReport>, StoreError> {
        let json: Option<String> = self
            .connect()?
            .query_row("SELECT report_json FROM replays WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()?
            .flatten();
        json.map(|value| serde_json::from_str(&value).map_err(StoreError::from))
            .transpose()
    }

    fn set_meta(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.connect()?.execute(
            "INSERT INTO app_meta(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    fn get_meta(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .connect()?
            .query_row("SELECT value FROM app_meta WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .optional()?)
    }
}

fn average(values: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let values: Vec<_> = values.flatten().filter(|value| value.is_finite()).collect();
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

fn canonical_mod_set(mod_names: &[String]) -> Vec<String> {
    let mut mods: Vec<_> = mod_names
        .iter()
        .map(|name| name.trim().to_ascii_uppercase())
        .filter(|name| !name.is_empty())
        .collect();
    mods.sort_unstable();
    mods.dedup();
    mods
}

fn clock_rate_key(clock_rate: f64) -> i64 {
    if clock_rate.is_finite() {
        (clock_rate * 1_000_000.0).round() as i64
    } else {
        1_000_000
    }
}

fn comparison_key(sample: &PerformanceSample) -> (&str, &[String], i64) {
    (
        sample.beatmap_hash.as_str(),
        sample.mod_set.as_slice(),
        sample.clock_rate_key,
    )
}

fn ensure_column(
    connection: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<(), StoreError> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let exists = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?
        .iter()
        .any(|name| name == column);
    if !exists {
        connection.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition}"
        ))?;
    }
    Ok(())
}

fn summarize_performance(samples: &[&PerformanceSample]) -> PerformanceMetrics {
    PerformanceMetrics {
        replay_count: samples.len(),
        beatmap_count: samples
            .iter()
            .map(|sample| sample.beatmap_hash.as_str())
            .collect::<HashSet<_>>()
            .len(),
        accuracy: average(samples.iter().map(|sample| sample.accuracy)),
        timing_error_ms: average(samples.iter().map(|sample| sample.timing_error_ms)),
        unstable_rate: average(samples.iter().map(|sample| sample.unstable_rate)),
        aim_error: average(samples.iter().map(|sample| sample.aim_error)),
        miss_per_replay: average(samples.iter().map(|sample| sample.miss)),
    }
}

fn metric_delta(current: Option<f64>, previous: Option<f64>) -> Option<f64> {
    current
        .zip(previous)
        .map(|(current, previous)| current - previous)
}

fn compare_performance(
    current: &[&PerformanceSample],
    previous: &[&PerformanceSample],
) -> PerformanceDeltas {
    if current.len() < 3 || previous.len() < 3 {
        return PerformanceDeltas {
            accuracy: None,
            timing_error_ms: None,
            unstable_rate: None,
            aim_error: None,
            miss_per_replay: None,
        };
    }
    let mut current_groups: HashMap<_, Vec<&PerformanceSample>> = HashMap::new();
    let mut previous_groups: HashMap<_, Vec<&PerformanceSample>> = HashMap::new();
    for sample in current {
        current_groups
            .entry(comparison_key(sample))
            .or_default()
            .push(sample);
    }
    for sample in previous {
        previous_groups
            .entry(comparison_key(sample))
            .or_default()
            .push(sample);
    }

    let mut accuracy = Vec::new();
    let mut timing = Vec::new();
    let mut unstable_rate = Vec::new();
    let mut aim = Vec::new();
    let mut miss = Vec::new();
    for (key, current_samples) in current_groups {
        let Some(previous_samples) = previous_groups.get(&key) else {
            continue;
        };
        let current = summarize_performance(&current_samples);
        let previous = summarize_performance(previous_samples);
        accuracy.push(metric_delta(current.accuracy, previous.accuracy));
        timing.push(metric_delta(
            current.timing_error_ms,
            previous.timing_error_ms,
        ));
        unstable_rate.push(metric_delta(current.unstable_rate, previous.unstable_rate));
        aim.push(metric_delta(current.aim_error, previous.aim_error));
        miss.push(metric_delta(
            current.miss_per_replay,
            previous.miss_per_replay,
        ));
    }

    PerformanceDeltas {
        accuracy: average(accuracy.into_iter()),
        timing_error_ms: average(timing.into_iter()),
        unstable_rate: average(unstable_rate.into_iter()),
        aim_error: average(aim.into_iter()),
        miss_per_replay: average(miss.into_iter()),
    }
}

fn summarize_beatmap(hash: String, samples: &[&PerformanceSample]) -> BeatmapPerformance {
    let latest = samples.last().expect("beatmap group cannot be empty");
    let metrics = summarize_performance(samples);
    let accuracy_values: Vec<_> = samples
        .iter()
        .filter_map(|sample| sample.accuracy)
        .collect();
    let best_accuracy = accuracy_values.iter().copied().max_by(f64::total_cmp);
    let latest_accuracy = accuracy_values.last().copied();
    let mut comparison_groups: HashMap<_, Vec<f64>> = HashMap::new();
    for sample in samples {
        if let Some(accuracy) = sample.accuracy {
            comparison_groups
                .entry((sample.mod_set.as_slice(), sample.clock_rate_key))
                .or_default()
                .push(accuracy);
        }
    }
    let accuracy_change = average(comparison_groups.into_values().map(|values| {
        if values.len() < 3 {
            return None;
        }
        let window = (values.len() / 2).clamp(1, 3);
        let early = values[..window].iter().sum::<f64>() / window as f64;
        let recent = values[values.len() - window..].iter().sum::<f64>() / window as f64;
        Some(recent - early)
    }));
    BeatmapPerformance {
        hash,
        title: latest.title.clone(),
        artist: latest.artist.clone(),
        difficulty_name: latest.difficulty_name.clone(),
        replay_count: samples.len(),
        average_accuracy: metrics.accuracy,
        best_accuracy,
        latest_accuracy,
        accuracy_change,
        average_timing_error_ms: metrics.timing_error_ms,
        average_aim_error: metrics.aim_error,
        miss_per_replay: metrics.miss_per_replay,
    }
}

pub fn default_lazer_files_root() -> Result<PathBuf, StoreError> {
    let app_data = env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| StoreError::MissingLazerStore("%APPDATA%\\osu\\files".to_string()))?;
    let root = app_data.join("osu").join("files");
    if root.is_dir() {
        Ok(root)
    } else {
        Err(StoreError::MissingLazerStore(root.display().to_string()))
    }
}

pub fn classify_file(path: &Path) -> Result<StoredFileKind, StoreError> {
    let mut file = File::open(path)?;
    let mut prefix = [0_u8; 40];
    let count = file.read(&mut prefix)?;
    let prefix = &prefix[..count];
    let text_prefix = String::from_utf8_lossy(prefix);
    if text_prefix
        .trim_start_matches('\u{feff}')
        .starts_with("osu file format")
    {
        return Ok(StoredFileKind::Beatmap);
    }
    if prefix.len() >= 6 && prefix[0] == 0 {
        let version = i32::from_le_bytes([prefix[1], prefix[2], prefix[3], prefix[4]]);
        if (10_000_000..=40_000_000).contains(&version) && matches!(prefix[5], 0x00 | 0x0b) {
            return Ok(StoredFileKind::Replay);
        }
    }
    Ok(StoredFileKind::Other)
}

fn delta(current: Option<f64>, previous: Option<f64>) -> Option<f64> {
    match (current, previous) {
        (Some(current), Some(previous)) => Some(current - previous),
        _ => None,
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(
        time: i64,
        hash: &str,
        accuracy: f64,
        ur: f64,
        aim: f64,
        miss: f64,
    ) -> PerformanceSample {
        PerformanceSample {
            played_at_ms: time,
            day: "2026-08-10".to_string(),
            beatmap_hash: hash.to_string(),
            title: "Map".to_string(),
            artist: "Artist".to_string(),
            difficulty_name: "Hard".to_string(),
            mod_set: Vec::new(),
            clock_rate_key: clock_rate_key(1.0),
            accuracy: Some(accuracy),
            timing_error_ms: Some(2.0),
            unstable_rate: Some(ur),
            aim_error: Some(aim),
            miss: Some(miss),
        }
    }

    #[test]
    fn performance_summary_averages_metrics_and_counts_maps() {
        let samples = [
            sample(1, "a", 95.0, 100.0, 20.0, 2.0),
            sample(2, "b", 97.0, 80.0, 16.0, 0.0),
        ];
        let references: Vec<_> = samples.iter().collect();
        let result = summarize_performance(&references);

        assert_eq!(result.replay_count, 2);
        assert_eq!(result.beatmap_count, 2);
        assert_eq!(result.accuracy, Some(96.0));
        assert_eq!(result.unstable_rate, Some(90.0));
        assert_eq!(result.miss_per_replay, Some(1.0));
    }

    #[test]
    fn performance_comparison_requires_three_replays_per_period() {
        let previous = [
            sample(1, "a", 94.0, 110.0, 22.0, 3.0),
            sample(2, "a", 95.0, 100.0, 20.0, 2.0),
            sample(3, "a", 96.0, 90.0, 18.0, 1.0),
        ];
        let current = [
            sample(4, "a", 97.0, 85.0, 17.0, 1.0),
            sample(5, "a", 98.0, 80.0, 16.0, 0.0),
            sample(6, "a", 99.0, 75.0, 15.0, 0.0),
        ];
        let previous_refs: Vec<_> = previous.iter().collect();
        let current_refs: Vec<_> = current.iter().collect();
        let result = compare_performance(&current_refs, &previous_refs);

        assert_eq!(result.accuracy, Some(3.0));
        assert_eq!(result.unstable_rate, Some(-20.0));
        assert_eq!(result.aim_error, Some(-4.0));

        let insufficient = compare_performance(&current_refs[..2], &previous_refs);
        assert_eq!(insufficient.accuracy, None);
    }

    #[test]
    fn performance_comparison_matches_map_mods_and_clock_rate() {
        assert_eq!(
            canonical_mod_set(&["hr".to_string(), "HD".to_string(), "HR".to_string()]),
            vec!["HD".to_string(), "HR".to_string()]
        );
        let with_context = |time, accuracy, mods: &[&str], clock_rate| {
            let mut value = sample(time, "a", accuracy, 90.0, 18.0, 1.0);
            value.mod_set =
                canonical_mod_set(&mods.iter().map(|name| name.to_string()).collect::<Vec<_>>());
            value.clock_rate_key = clock_rate_key(clock_rate);
            value
        };
        let previous = [
            with_context(1, 90.0, &[], 1.0),
            with_context(2, 90.0, &[], 1.0),
            with_context(3, 90.0, &[], 1.0),
            with_context(4, 100.0, &["DT"], 1.5),
            with_context(5, 100.0, &["DT"], 1.5),
            with_context(6, 100.0, &["DT"], 1.5),
        ];
        let current = [
            with_context(7, 90.0, &[], 1.0),
            with_context(8, 100.0, &["DT"], 1.5),
            with_context(9, 100.0, &["DT"], 1.5),
            with_context(10, 100.0, &["DT"], 1.5),
            with_context(11, 100.0, &["DT"], 1.5),
            with_context(12, 100.0, &["DT"], 1.5),
        ];
        let previous_refs: Vec<_> = previous.iter().collect();
        let current_refs: Vec<_> = current.iter().collect();

        let result = compare_performance(&current_refs, &previous_refs);
        assert_eq!(result.accuracy, Some(0.0));

        let different_rate = [
            with_context(13, 100.0, &["DT"], 1.2),
            with_context(14, 100.0, &["DT"], 1.2),
            with_context(15, 100.0, &["DT"], 1.2),
        ];
        let different_rate_refs: Vec<_> = different_rate.iter().collect();
        let result = compare_performance(&different_rate_refs, &previous_refs[..3]);
        assert_eq!(result.accuracy, None);

        let map_samples = [
            with_context(16, 90.0, &[], 1.0),
            with_context(17, 91.0, &[], 1.0),
            with_context(18, 92.0, &[], 1.0),
            with_context(19, 100.0, &["DT"], 1.5),
            with_context(20, 99.0, &["DT"], 1.5),
            with_context(21, 98.0, &["DT"], 1.5),
        ];
        let map_refs: Vec<_> = map_samples.iter().collect();
        let result = summarize_beatmap("a".to_string(), &map_refs);
        assert_eq!(result.accuracy_change, Some(0.0));
    }

    #[test]
    fn ranked_replays_view_excludes_unranked_and_unknown_maps() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE replays (id TEXT PRIMARY KEY, beatmap_hash TEXT NOT NULL);
                 CREATE TABLE official_scores (beatmap_hash TEXT, ranked_status TEXT);
                 INSERT INTO replays VALUES
                    ('ranked-play', 'RANKED-MAP'),
                    ('approved-play', 'approved-map'),
                    ('loved-play', 'loved-map'),
                    ('unknown-play', 'unknown-map');
                 INSERT INTO official_scores VALUES
                    ('ranked-map', 'ranked'),
                    ('APPROVED-MAP', 'approved'),
                    ('loved-map', 'loved');",
            )
            .unwrap();
        connection.execute_batch(RANKED_REPLAYS_VIEW_SQL).unwrap();

        let ids: Vec<String> = connection
            .prepare("SELECT id FROM ranked_replays ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        assert_eq!(ids, ["approved-play", "ranked-play"]);
    }
}

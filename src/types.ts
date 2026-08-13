export type FileSelection = {
  path: string;
  name: string;
};

export type ReplayInfo = {
  player_name: string;
  beatmap_hash: string;
  replay_hash: string;
  game_version: number;
  mods: number;
  mod_names: string[];
  frame_count: number;
  press_count: number;
  count_300: number;
  count_100: number;
  count_50: number;
  count_geki: number;
  count_katu: number;
  count_miss: number;
  total_score: number;
  max_combo: number;
  perfect: boolean;
  played_at_ms: number;
  legacy_online_id: number;
  online_id: number;
  client_version: string;
  rank: string | null;
  user_id: number;
  total_score_without_mods: number | null;
  mods_json: unknown;
  statistics_json: unknown;
  maximum_statistics_json: unknown;
  pauses: number[];
};

export type BeatmapInfo = {
  title: string;
  artist: string;
  difficulty_name: string;
  creator: string;
  hash: string;
  circle_size: number;
  overall_difficulty: number;
  object_count: number;
};

export type ObjectAnalysis = {
  index: number;
  object_type: string;
  target_time: number;
  target_x: number;
  target_y: number;
  radius: number;
  input_time: number | null;
  input_x: number | null;
  input_y: number | null;
  key: string | null;
  timing_error_ms: number | null;
  realtime_timing_error_ms: number | null;
  distance_error: number | null;
  normalized_distance: number | null;
  longitudinal_error: number | null;
  lateral_error: number | null;
  judgement: string;
  diagnosis: string;
  confidence: number;
};

export type AnalysisSummary = {
  accuracy: number;
  great: number;
  ok: number;
  meh: number;
  miss: number;
  average_timing_error_ms: number | null;
  median_timing_error_ms: number | null;
  unstable_rate: number | null;
  average_aim_error: number | null;
  late_ratio: number | null;
  analyzed_objects: number;
};

export type AnalysisReport = {
  replay: ReplayInfo;
  beatmap: BeatmapInfo;
  summary: AnalysisSummary;
  objects: ObjectAnalysis[];
  warnings: string[];
  clock_rate: number;
};

export type MonitorStatus = {
  root: string;
  active: boolean;
  scanning: boolean;
  beatmaps_cached: number;
  replay_count: number;
  recent_24h: number;
  waiting_for_beatmap: number;
  last_scan_ms: number | null;
  last_error: string | null;
};

export type HistoryItem = {
  id: string;
  played_at_ms: number;
  imported_at_ms: number;
  player_name: string;
  beatmap_hash: string;
  title: string;
  artist: string;
  difficulty_name: string;
  mod_names: string[];
  clock_rate: number;
  total_score: number;
  max_combo: number;
  official_accuracy: number;
  analysis_accuracy: number | null;
  average_timing_error_ms: number | null;
  unstable_rate: number | null;
  average_aim_error: number | null;
  miss: number | null;
  status: "analyzed" | "waiting_beatmap" | "error";
  error: string | null;
  attempt_count: number;
  accuracy_delta: number | null;
  timing_delta: number | null;
  aim_delta: number | null;
  miss_delta: number | null;
  beatmap_cache_hit: boolean;
};

export type OfficialStatus = {
  configured: boolean;
  user_id: number | null;
  score_count: number;
  last_sync_ms: number | null;
  last_error: string | null;
};

export type OfficialSyncResult = {
  fetched: number;
  stored: number;
  failed: number;
  status: OfficialStatus;
};

export type OfficialScoreItem = {
  score_id: string;
  artist: string;
  title: string;
  difficulty_name: string;
  pp: number | null;
  accuracy: number | null;
  max_combo: number | null;
  miss: number | null;
  star_rating: number | null;
  ranked_status: string | null;
  played_at: string | null;
};

export type OfficialDashboard = {
  score_count: number;
  official_pp: number | null;
  average_pp: number | null;
  best_pp: number | null;
  average_accuracy: number | null;
  average_star_rating: number | null;
  average_miss: number | null;
  scores: OfficialScoreItem[];
};

export type SessionDashboard = {
  monitor: MonitorStatus;
  history: HistoryItem[];
};

export type PerformanceMetrics = {
  replay_count: number;
  beatmap_count: number;
  accuracy: number | null;
  timing_error_ms: number | null;
  unstable_rate: number | null;
  aim_error: number | null;
  miss_per_replay: number | null;
};

export type PerformanceDeltas = Omit<PerformanceMetrics, "replay_count" | "beatmap_count">;

export type PerformanceTrendPoint = Omit<PerformanceMetrics, "beatmap_count"> & { day: string };

export type BeatmapPerformance = {
  hash: string;
  title: string;
  artist: string;
  difficulty_name: string;
  replay_count: number;
  average_accuracy: number | null;
  best_accuracy: number | null;
  latest_accuracy: number | null;
  accuracy_change: number | null;
  average_timing_error_ms: number | null;
  average_aim_error: number | null;
  miss_per_replay: number | null;
};

export type BeatmapOption = {
  hash: string;
  title: string;
  artist: string;
  difficulty_name: string;
  replay_count: number;
};

export type PerformanceDashboard = {
  range_days: number;
  beatmap_hash: string | null;
  current: PerformanceMetrics;
  deltas: PerformanceDeltas;
  trend: PerformanceTrendPoint[];
  beatmaps: BeatmapPerformance[];
  available_beatmaps: BeatmapOption[];
};

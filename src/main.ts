import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AnalysisReport, BeatmapPerformance, HistoryItem, ObjectAnalysis, OfficialDashboard, OfficialStatus, OfficialSyncResult, PerformanceDashboard, SessionDashboard } from "./types";
import "./styles.css";

const app = document.querySelector<HTMLDivElement>("#app")!;
let dashboard: SessionDashboard | null = null;
let report: AnalysisReport | null = null;
let selectedId: string | null = null;
let loading = true;
let loadingReport = false;
let errorMessage = "";
let toastMessage = "";
let activeTab: "history" | "performance" | "official" = "history";
let performance: PerformanceDashboard | null = null;
let performanceRange = 30;
let performanceBeatmap = "";
let loadingPerformance = false;
let officialStatus: OfficialStatus | null = null;
let officialDashboard: OfficialDashboard | null = null;
let syncingOfficial = false;
let beatmapSort: "recent" | "plays" | "accuracy" | "title" = "recent";
const expandedBeatmaps = new Set<string>();

type BeatmapGroup = {
  hash: string;
  artist: string;
  title: string;
  difficultyName: string;
  replays: HistoryItem[];
  latest: HistoryItem;
  bestAccuracy: number | null;
};

function escapeHtml(value: string): string {
  return value.replace(/[&<>'"]/g, (char) => ({
    "&": "&amp;", "<": "&lt;", ">": "&gt;", "'": "&#39;", '"': "&quot;"
  })[char]!);
}

function formatNumber(value: number | null | undefined, digits = 1): string {
  return value == null || !Number.isFinite(value) ? "—" : value.toFixed(digits);
}

function formatMetric(value: number | null | undefined, suffix = "", digits = 1): string {
  const formatted = formatNumber(value, digits);
  return formatted === "—" ? formatted : `${formatted}${suffix}`;
}

function formatDate(timestamp: number): string {
  if (!timestamp || timestamp < 0) return "Không rõ thời gian";
  return new Intl.DateTimeFormat("vi-VN", {
    day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit"
  }).format(new Date(timestamp));
}

function formatRelative(timestamp: number): string {
  const minutes = Math.max(0, Math.floor((Date.now() - timestamp) / 60_000));
  if (minutes < 1) return "vừa xong";
  if (minutes < 60) return `${minutes} phút trước`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} giờ trước`;
  return formatDate(timestamp);
}

function resultClass(result: string): string {
  return result.toLowerCase().replaceAll(" ", "-");
}

function replayComparisonKey(item: HistoryItem): string {
  const mods = [...new Set(item.mod_names.map((name) => name.trim().toUpperCase()).filter(Boolean))]
    .sort()
    .join(",");
  return `${item.beatmap_hash}\u0000${mods}\u0000${item.clock_rate.toFixed(6)}`;
}

function signed(value: number | null | undefined, suffix = "", digits = 2): string {
  if (value == null || !Number.isFinite(value)) return "—";
  return `${value > 0 ? "+" : ""}${value.toFixed(digits)}${suffix}`;
}

function deltaClass(value: number | null, lowerIsBetter = false): string {
  if (value == null || Math.abs(value) < 0.001) return "neutral";
  const improved = lowerIsBetter ? value < 0 : value > 0;
  return improved ? "positive" : "negative";
}

function renderTrend(item: HistoryItem): string {
  const comparisonKey = replayComparisonKey(item);
  const attempts = (dashboard?.history ?? [])
    .filter((entry) => replayComparisonKey(entry) === comparisonKey && entry.analysis_accuracy != null)
    .slice()
    .reverse();
  if (attempts.length < 2) {
    return `<div class="trend-empty">Cần thêm replay cùng map, mod và tốc độ để tạo xu hướng.</div>`;
  }
  const values = attempts.map((entry) => entry.analysis_accuracy!);
  const min = Math.min(...values, 90);
  const range = Math.max(0.5, 100 - min);
  const points = values.map((value, index) => {
    const x = attempts.length === 1 ? 0 : (index / (attempts.length - 1)) * 400;
    const y = 82 - ((value - min) / range) * 68;
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  }).join(" ");
  const dots = values.map((value, index) => {
    const x = (index / (attempts.length - 1)) * 400;
    const y = 82 - ((value - min) / range) * 68;
    return `<circle cx="${x}" cy="${y}" r="3"><title>${value.toFixed(2)}%</title></circle>`;
  }).join("");
  return `<svg class="trend-chart" viewBox="0 0 400 92" preserveAspectRatio="none" role="img" aria-label="Xu hướng accuracy">
    <line x1="0" y1="82" x2="400" y2="82"/><polyline points="${points}"/>${dots}
  </svg>`;
}

function renderPlayfield(data: AnalysisReport): string {
  const points = data.objects.slice(0, 450).map((object) => {
    const target = `<circle class="target ${resultClass(object.judgement)}" cx="${object.target_x}" cy="${object.target_y}" r="${Math.max(2.8, object.radius * 0.13)}"><title>#${object.index + 1} ${object.judgement}</title></circle>`;
    if (object.input_x == null || object.input_y == null) return target;
    return `${target}<line x1="${object.target_x}" y1="${object.target_y}" x2="${object.input_x}" y2="${object.input_y}" class="error-line"/><circle class="input-dot" cx="${object.input_x}" cy="${object.input_y}" r="2.2"/>`;
  }).join("");
  return `<svg class="playfield" viewBox="0 0 512 384" role="img" aria-label="Sai lệch vị trí trên playfield">${points}</svg>`;
}

function renderTable(objects: ObjectAnalysis[]): string {
  return objects.slice(0, 300).map((object) => `
    <tr>
      <td class="mono">${object.index + 1}</td>
      <td>${escapeHtml(object.object_type)}</td>
      <td><span class="result ${resultClass(object.judgement)}">${escapeHtml(object.judgement)}</span></td>
      <td class="mono">${object.timing_error_ms == null ? "—" : signed(object.timing_error_ms, "", 1)}</td>
      <td class="mono">${formatNumber(object.distance_error, 1)}</td>
      <td class="mono">${formatNumber(object.normalized_distance, 2)}</td>
      <td>${escapeHtml(object.diagnosis)}</td>
      <td class="mono">${Math.round(object.confidence * 100)}%</td>
    </tr>`).join("");
}

function groupHistoryByBeatmap(history: HistoryItem[]): BeatmapGroup[] {
  const groups = new Map<string, BeatmapGroup>();
  for (const item of history) {
    const existing = groups.get(item.beatmap_hash);
    if (existing) {
      existing.replays.push(item);
      if (item.analysis_accuracy != null && (existing.bestAccuracy == null || item.analysis_accuracy > existing.bestAccuracy)) {
        existing.bestAccuracy = item.analysis_accuracy;
      }
      continue;
    }
    groups.set(item.beatmap_hash, {
      hash: item.beatmap_hash,
      artist: item.artist,
      title: item.title,
      difficultyName: item.difficulty_name,
      replays: [item],
      latest: item,
      bestAccuracy: item.analysis_accuracy,
    });
  }

  return [...groups.values()].sort((a, b) => {
    if (beatmapSort === "plays") return b.latest.attempt_count - a.latest.attempt_count || b.latest.played_at_ms - a.latest.played_at_ms;
    if (beatmapSort === "accuracy") return (b.bestAccuracy ?? -1) - (a.bestAccuracy ?? -1) || b.latest.played_at_ms - a.latest.played_at_ms;
    if (beatmapSort === "title") return `${a.artist} ${a.title} ${a.difficultyName}`.localeCompare(`${b.artist} ${b.title} ${b.difficultyName}`, "vi");
    return b.latest.played_at_ms - a.latest.played_at_ms;
  });
}

function renderHistoryItem(item: HistoryItem): string {
  const selected = item.id === selectedId ? "selected" : "";
  const mods = item.mod_names.length ? item.mod_names.join("") : "NM";
  const status = item.status === "analyzed" ? "ready" : item.status === "error" ? "failed" : "waiting";
  return `<button class="history-item ${selected}" data-replay-id="${escapeHtml(item.id)}">
    <span class="history-status ${status}" aria-hidden="true"></span>
    <span class="sr-only">${status === "ready" ? "Đã phân tích" : status === "failed" ? "Phân tích lỗi" : "Đang chờ beatmap"}</span>
    <span class="history-main">
      <span class="history-title">${formatDate(item.played_at_ms)}</span>
      <span class="history-meta">${escapeHtml(mods)} · ${item.max_combo}× combo · ${item.miss ?? "—"} miss</span>
    </span>
    <span class="history-score">
      <b>${item.analysis_accuracy == null ? "Đang chờ" : `${item.analysis_accuracy.toFixed(2)}%`}</b>
      <small class="${deltaClass(item.accuracy_delta)}">${signed(item.accuracy_delta, "%")}</small>
    </span>
  </button>`;
}

function renderBeatmapGroup(group: BeatmapGroup): string {
  const isExpanded = expandedBeatmaps.has(group.hash);
  const hasWaiting = group.replays.some((item) => item.status === "waiting_beatmap");
  const hasError = group.replays.some((item) => item.status === "error");
  const status = hasWaiting ? "waiting" : hasError ? "failed" : "ready";
  return `<section class="beatmap-group ${isExpanded ? "expanded" : ""}">
    <button class="beatmap-header" data-beatmap-hash="${escapeHtml(group.hash)}" aria-expanded="${isExpanded}">
      <span class="history-status ${status}" aria-hidden="true"></span>
      <span class="sr-only">${status === "ready" ? "Tất cả replay đã phân tích" : status === "failed" ? "Có replay phân tích lỗi" : "Có replay đang chờ beatmap"}</span>
      <span class="history-main">
        <span class="history-title">${escapeHtml(group.artist)} — ${escapeHtml(group.title)}</span>
        <span class="history-meta">[${escapeHtml(group.difficultyName)}] · chơi gần nhất ${formatRelative(group.latest.played_at_ms)}</span>
      </span>
      <span class="beatmap-summary"><b>${group.latest.attempt_count}</b><small>lần chơi</small></span>
      <span class="group-chevron">⌄</span>
    </button>
    ${isExpanded ? `<div class="beatmap-replays">${group.replays.map(renderHistoryItem).join("")}</div>` : ""}
  </section>`;
}

function renderOfficialBar(): string {
  if (!officialStatus?.configured) {
    return `<section class="official-connect">
      <div><span class="eyebrow">Kết nối osu! API</span><strong>Ghép replay cục bộ với score chính thức</strong><small>Client secret được lưu an toàn trong Windows Credential Manager.</small></div>
      <form id="official-config-form">
        <label><span>osu! user ID</span><input name="userId" type="number" min="1" value="${officialStatus?.user_id ?? 16747408}" required></label>
        <label><span>OAuth client ID</span><input name="clientId" type="number" min="1" required></label>
        <label><span>Client secret</span><input name="clientSecret" type="password" required></label>
        <button type="submit">Kết nối</button>
      </form>
    </section>`;
  }
  return `<section class="official-connect connected">
    <div><span class="eyebrow">osu! API · User ${officialStatus.user_id}</span><strong>${officialStatus.score_count} score chính thức đã lưu</strong><small>${officialStatus.last_sync_ms ? `Đồng bộ ${formatRelative(officialStatus.last_sync_ms)}` : "Chưa đồng bộ"}${officialStatus.last_error ? ` · ${escapeHtml(officialStatus.last_error)}` : ""}</small></div>
    <div class="official-actions"><button id="official-sync" class="secondary" ${syncingOfficial ? "disabled" : ""}>${syncingOfficial ? "Đang đồng bộ…" : "Đồng bộ score"}</button></div>
  </section>`;
}

function renderOfficialChart(data: OfficialDashboard): string {
  const scores = data.scores
    .filter((score) => score.pp != null && score.played_at)
    .slice()
    .sort((a, b) => Date.parse(a.played_at!) - Date.parse(b.played_at!));
  if (scores.length < 2) return `<div class="performance-chart-empty">Cần ít nhất 2 score chính thức có PP để vẽ xu hướng.</div>`;
  const values = scores.map((score) => score.pp!);
  const rawMin = Math.min(...values);
  const rawMax = Math.max(...values);
  const padding = Math.max(5, (rawMax - rawMin) * 0.12);
  const yMin = Math.max(0, Math.floor((rawMin - padding) / 10) * 10);
  const yMax = Math.ceil((rawMax + padding) / 10) * 10 || 10;
  const xFor = (index: number) => 72 + index / (scores.length - 1) * 692;
  const yFor = (value: number) => 172 - (value - yMin) / (yMax - yMin) * 132;
  const points = scores.map((score, index) => `${xFor(index).toFixed(1)},${yFor(score.pp!).toFixed(1)}`).join(" ");
  const average = values.reduce((sum, value) => sum + value, 0) / values.length;
  const yTicks = Array.from({ length: 5 }, (_, index) => yMin + (yMax - yMin) * index / 4).reverse();
  const xIndexes = [...new Set([0, Math.round((scores.length - 1) / 3), Math.round((scores.length - 1) * 2 / 3), scores.length - 1])];
  return `<div class="chart-with-legend"><svg class="performance-chart official-chart" viewBox="0 0 800 220" preserveAspectRatio="xMidYMid meet" role="img" aria-label="PP của các score chính thức đã đồng bộ theo thời gian">
    ${yTicks.map((value) => `<line class="grid-line" x1="72" y1="${yFor(value)}" x2="764" y2="${yFor(value)}"/><text class="axis-label" x="62" y="${yFor(value) + 3}" text-anchor="end">${value.toFixed(0)} pp</text>`).join("")}
    <line class="average-line" x1="72" y1="${yFor(average)}" x2="764" y2="${yFor(average)}"/><text class="average-label" x="760" y="${yFor(average) - 5}" text-anchor="end">TB ${average.toFixed(1)} pp</text>
    <polyline class="data-line" points="${points}"/>
    ${scores.map((score, index) => `<circle class="data-point" cx="${xFor(index)}" cy="${yFor(score.pp!)}" r="3.4"><title>${score.artist} — ${score.title}\n${score.pp!.toFixed(2)} pp · ${formatNumber(score.star_rating, 2)}★ · ${formatNumber(score.accuracy == null ? null : score.accuracy * 100, 2)}%</title></circle>`).join("")}
    ${xIndexes.map((index) => `<text class="axis-label" x="${xFor(index)}" y="205" text-anchor="${index === 0 ? "start" : index === scores.length - 1 ? "end" : "middle"}">${new Intl.DateTimeFormat("vi-VN", { day: "2-digit", month: "2-digit", year: "2-digit" }).format(new Date(scores[index].played_at!))}</text>`).join("")}
  </svg><div class="chart-legend"><span><i class="legend-data"></i>PP từng score</span><span><i class="legend-average"></i>PP trung bình</span><b>${scores.length} score có PP</b></div></div>`;
}

function renderOfficial(): string {
  const data = officialDashboard;
  return `<section class="official-view">
    <div class="official-heading"><span class="eyebrow">Dữ liệu trực tuyến</span><h2>Score chính thức</h2><p>Dữ liệu lấy trực tiếp từ osu! API, tách biệt với phân tích replay cục bộ.</p></div>
    ${renderOfficialBar()}
    ${!data ? `<div class="official-empty">${officialStatus?.configured ? "Bấm Đồng bộ score để tải danh sách recent và best." : "Cấu hình OAuth để bắt đầu tải score chính thức."}</div>` : `
      <div class="performance-summary official-summary"><article><span>Score đã đồng bộ</span><strong>${data.score_count}</strong><p>Recent + best</p></article><article><span>PP hồ sơ chính thức</span><strong>${formatNumber(data.official_pp, 2)}</strong><p>Đồng bộ từ hồ sơ osu!</p></article><article><span>Accuracy chính thức</span><strong>${formatNumber(data.average_accuracy == null ? null : data.average_accuracy * 100, 2)}%</strong><p>Do osu! cung cấp</p></article><article><span>Độ khó trung bình</span><strong>${formatNumber(data.average_star_rating, 2)}★</strong><p>${formatNumber(data.average_miss, 2)} miss/score</p></article></div>
      <article class="panel official-chart-panel"><div class="panel-title"><div><h3>PP theo thời gian</h3></div><b>Mẫu recent + best</b></div>${renderOfficialChart(data)}</article>
      <article class="panel official-table"><div class="panel-title"><div><h3>Score recent và best</h3></div><small>${data.scores.length} bản ghi</small></div><div class="table-wrap"><table><thead><tr><th scope="col">Thời gian</th><th scope="col">Beatmap</th><th scope="col">PP</th><th scope="col">Độ khó</th><th scope="col">Accuracy</th><th scope="col">Combo</th><th scope="col">Miss</th><th scope="col">Trạng thái</th></tr></thead><tbody>${data.scores.map((score) => `<tr><td class="mono">${score.played_at ? formatDate(Date.parse(score.played_at)) : "—"}</td><td><b>${escapeHtml(score.artist)} — ${escapeHtml(score.title)}</b><br><small>[${escapeHtml(score.difficulty_name)}]</small></td><td class="mono">${formatNumber(score.pp, 2)}</td><td class="mono">${formatNumber(score.star_rating, 2)}★</td><td class="mono">${formatNumber(score.accuracy == null ? null : score.accuracy * 100, 2)}%</td><td class="mono">${score.max_combo ?? "—"}×</td><td class="mono">${score.miss ?? "—"}</td><td>${escapeHtml(score.ranked_status ?? "—")}</td></tr>`).join("")}</tbody></table></div></article>`}
  </section>`;
}

function renderPerformanceChart(data: PerformanceDashboard): string {
  const points = data.trend.filter((point) => point.accuracy != null);
  if (points.length < 2) return `<div class="performance-chart-empty">Cần dữ liệu từ ít nhất 2 ngày để vẽ xu hướng.</div>`;
  const values = points.map((point) => point.accuracy!);
  const rawMin = Math.min(...values);
  const rawMax = Math.max(...values);
  const padding = Math.max(0.5, (rawMax - rawMin) * 0.12);
  const minimum = Math.max(0, Math.floor((rawMin - padding) * 2) / 2);
  const maximum = Math.min(100, Math.ceil((rawMax + padding) * 2) / 2);
  const range = Math.max(0.5, maximum - minimum);
  const xFor = (index: number) => 72 + index / (values.length - 1) * 692;
  const yFor = (value: number) => 172 - (value - minimum) / range * 132;
  const coordinates = values.map((value, index) => {
    const x = xFor(index);
    const y = yFor(value);
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  }).join(" ");
  const dots = points.map((point, index) => {
    const x = xFor(index);
    const y = yFor(point.accuracy!);
    return `<circle class="data-point" cx="${x}" cy="${y}" r="3.2"><title>${point.day}: ${point.accuracy!.toFixed(2)}% · ${point.replay_count} replay</title></circle>`;
  }).join("");
  const average = values.reduce((sum, value) => sum + value, 0) / values.length;
  const yTicks = Array.from({ length: 5 }, (_, index) => minimum + range * index / 4).reverse();
  const xIndexes = [...new Set([0, Math.round((points.length - 1) / 3), Math.round((points.length - 1) * 2 / 3), points.length - 1])];
  return `<div class="chart-with-legend"><svg class="performance-chart" viewBox="0 0 800 220" preserveAspectRatio="xMidYMid meet" role="img" aria-label="Xu hướng accuracy theo ngày">
    ${yTicks.map((value) => `<line class="grid-line" x1="72" y1="${yFor(value)}" x2="764" y2="${yFor(value)}"/><text class="axis-label" x="62" y="${yFor(value) + 3}" text-anchor="end">${value.toFixed(1)}%</text>`).join("")}
    <line class="average-line" x1="72" y1="${yFor(average)}" x2="764" y2="${yFor(average)}"/><text class="average-label" x="760" y="${yFor(average) - 5}" text-anchor="end">TB ${average.toFixed(2)}%</text>
    <polyline class="data-line" points="${coordinates}"/>${dots}
    ${xIndexes.map((index) => `<text class="axis-label" x="${xFor(index)}" y="205" text-anchor="${index === 0 ? "start" : index === points.length - 1 ? "end" : "middle"}">${points[index].day.slice(5).replace("-", "/")}</text>`).join("")}
  </svg><div class="chart-legend"><span><i class="legend-data"></i>Accuracy theo ngày</span><span><i class="legend-average"></i>Accuracy trung bình</span><b>${points.length} ngày</b></div></div>`;
}

function renderPerformanceInsight(data: PerformanceDashboard): string {
  if (data.current.replay_count < 10) return `<div class="performance-notice">Mẫu hiện có ${data.current.replay_count} replay. Cần thêm dữ liệu trước khi đánh giá xu hướng; các chỉ số bên cạnh chỉ để tham khảo.</div>`;
  const insights: string[] = [];
  const delta = data.deltas;
  if (delta.accuracy != null) insights.push(delta.accuracy >= 0.15 ? `Có dấu hiệu accuracy tăng ${delta.accuracy.toFixed(2)}% so với kỳ trước.` : delta.accuracy <= -0.15 ? `Có dấu hiệu accuracy giảm ${Math.abs(delta.accuracy).toFixed(2)}% so với kỳ trước.` : "Accuracy chưa thay đổi rõ rệt.");
  if (delta.unstable_rate != null) insights.push(delta.unstable_rate < -1 ? `Có dấu hiệu timing ổn định hơn, UR giảm ${Math.abs(delta.unstable_rate).toFixed(1)}.` : delta.unstable_rate > 1 ? `Độ phân tán timing có dấu hiệu tăng ${delta.unstable_rate.toFixed(1)} UR.` : "Độ ổn định timing chưa thay đổi rõ rệt.");
  if (delta.aim_error != null) insights.push(performanceBeatmap
    ? delta.aim_error < -0.5 ? `Sai lệch aim giảm ${Math.abs(delta.aim_error).toFixed(1)} osu!px trên beatmap đã chọn.` : delta.aim_error > 0.5 ? `Sai lệch aim tăng ${delta.aim_error.toFixed(1)} osu!px trên beatmap đã chọn.` : "Sai lệch aim chưa thay đổi rõ rệt trên beatmap đã chọn."
    : "Aim đang tổng hợp nhiều beatmap có kích thước circle khác nhau, vì vậy không dùng chỉ số này để kết luận xu hướng.");
  if (!insights.length) insights.push("Chưa đủ dữ liệu ở kỳ trước để kết luận xu hướng; các chỉ số hiện tại vẫn được hiển thị bình thường.");
  return `<div class="performance-insights">${insights.map((insight) => `<div><i></i><p>${escapeHtml(insight)}</p></div>`).join("")}</div>`;
}

function renderMapPerformance(items: BeatmapPerformance[], empty: string): string {
  if (!items.length) return `<div class="performance-list-empty">${empty}</div>`;
  return items.slice(0, 6).map((item) => `<div class="performance-map-row">
    <div><b>${escapeHtml(item.artist)} — ${escapeHtml(item.title)}</b><small>[${escapeHtml(item.difficulty_name)}] · ${item.replay_count} replay</small></div>
    <span class="${deltaClass(item.accuracy_change)}">${signed(item.accuracy_change, "%")}</span>
  </div>`).join("");
}

function renderPerformance(): string {
  if (loadingPerformance && !performance) return `<section class="performance-loading"><div class="pending-ring"></div><h2>Đang tổng hợp hiệu suất</h2><p>Chỉ đọc chỉ số tóm tắt, không tải dữ liệu từng object của replay.</p></section>`;
  if (!performance) return `<section class="performance-loading"><h2>Không thể tải dữ liệu hiệu suất</h2><p>${escapeHtml(errorMessage)}</p></section>`;
  const data = performance;
  const improved = data.beatmaps.filter((item) => (item.accuracy_change ?? 0) > 0).sort((a, b) => (b.accuracy_change ?? 0) - (a.accuracy_change ?? 0));
  const declined = data.beatmaps.filter((item) => (item.accuracy_change ?? 0) < 0).sort((a, b) => (a.accuracy_change ?? 0) - (b.accuracy_change ?? 0));
  const frequent = [...data.beatmaps].sort((a, b) => b.replay_count - a.replay_count);
  const rangeLabel = performanceRange ? `${performanceRange} ngày trước` : "nửa đầu lịch sử";
  return `<section class="performance-view">
    <div class="performance-toolbar">
      <div><span class="eyebrow">Tiến trình người chơi</span><h2>Hiệu suất theo thời gian</h2></div>
      <div class="performance-filters">
        <select id="performance-beatmap" aria-label="Lọc theo beatmap"><option value="">Tất cả beatmap</option>${data.available_beatmaps.map((map) => `<option value="${escapeHtml(map.hash)}" ${map.hash === performanceBeatmap ? "selected" : ""}>${escapeHtml(map.artist)} — ${escapeHtml(map.title)} [${escapeHtml(map.difficulty_name)}]</option>`).join("")}</select>
        <select id="performance-range" aria-label="Khoảng thời gian"><option value="7" ${performanceRange === 7 ? "selected" : ""}>7 ngày</option><option value="30" ${performanceRange === 30 ? "selected" : ""}>30 ngày</option><option value="90" ${performanceRange === 90 ? "selected" : ""}>90 ngày</option><option value="0" ${performanceRange === 0 ? "selected" : ""}>Toàn bộ</option></select>
      </div>
    </div>
    <div class="performance-summary">
      <article class="volume-card"><span>Quy mô dữ liệu</span><dl class="summary-counts" aria-label="${data.current.replay_count} replay trên ${data.current.beatmap_count} beatmap"><div><dt>Replay</dt><dd>${data.current.replay_count.toLocaleString("vi-VN")}</dd></div><div><dt>Beatmap</dt><dd>${data.current.beatmap_count.toLocaleString("vi-VN")}</dd></div></dl><p>Trong khoảng đã chọn</p></article>
      <article><span>Accuracy trung bình</span><strong>${formatMetric(data.current.accuracy, "%", 2)}</strong><p class="${deltaClass(data.deltas.accuracy)}">${signed(data.deltas.accuracy, "%")} so với ${rangeLabel}</p></article>
      <article><span>Timing trung bình</span><strong>${signed(data.current.timing_error_ms, " ms", 1)}</strong><p class="${deltaClass(data.deltas.unstable_rate, true)}">UR ${formatMetric(data.current.unstable_rate)} · ${signed(data.deltas.unstable_rate)} so với ${rangeLabel}</p></article>
      <article><span>Aim trung bình${performanceBeatmap ? "" : " (tham khảo)"}</span><strong>${formatMetric(data.current.aim_error, " px")}</strong><p class="${deltaClass(data.deltas.aim_error, true)}">${signed(data.deltas.aim_error, " px", 1)} so với ${rangeLabel}</p><small class="summary-note">${formatMetric(data.current.miss_per_replay, " miss/replay", 2)}</small></article>
    </div>
    <div class="performance-grid-main">
      <article class="panel performance-chart-panel"><div class="panel-title"><div><h3>Accuracy trung bình theo ngày</h3></div><b>${data.trend.length} ngày có dữ liệu</b></div>${renderPerformanceChart(data)}</article>
      <article class="panel performance-insight-panel"><div class="panel-title"><div><h3>Tín hiệu hiện tại</h3></div></div>${renderPerformanceInsight(data)}</article>
    </div>
    <div class="performance-map-grid">
      <article class="panel"><div class="panel-title"><div><h3>Cải thiện nhiều nhất</h3></div></div>${renderMapPerformance(improved, "Chưa có beatmap đủ dữ liệu tăng trưởng.")}</article>
      <article class="panel"><div class="panel-title"><div><h3>Cần chú ý</h3></div></div>${renderMapPerformance(declined, "Không có beatmap giảm rõ rệt.")}</article>
      <article class="panel"><div class="panel-title"><div><h3>Chơi thường xuyên</h3></div></div>${renderMapPerformance(frequent, "Chưa có replay trong khoảng này.")}</article>
    </div>
  </section>`;
}

function renderDetail(item: HistoryItem | undefined): string {
  if (!item) {
    return `<section class="detail-empty"><div class="radar"><i></i><i></i><i></i></div><h2>${loading ? "Đang quét kho osu!lazer" : "Chưa có replay"}</h2><p>${loading ? "Replay cũ và mới sẽ tự xuất hiện sau khi quá trình quét hoàn tất." : "Chơi xong một beatmap trong osu!lazer, Session Lens sẽ tự nhập replay."}</p></section>`;
  }
  if (item.status !== "analyzed") {
    return `<section class="detail-empty compact"><div class="pending-ring"></div><h2>${item.status === "error" ? "Không thể phân tích replay" : "Đang chờ beatmap"}</h2><p>${escapeHtml(item.error ?? "Session Lens sẽ tự thử lại khi tìm thấy beatmap đúng hash.")}</p></section>`;
  }
  if (loadingReport || !report || report.replay.replay_hash !== item.id && item.id !== selectedId) {
    return `<section class="detail-empty compact"><div class="pending-ring"></div><h2>Đang tải phân tích</h2></section>`;
  }

  const summary = report.summary;
  return `<div class="detail-content">
    <section class="detail-heading">
      <div><span class="eyebrow">Replay #${item.attempt_count} cùng map/mod/tốc độ</span><h2>${escapeHtml(item.artist)} — ${escapeHtml(item.title)}</h2><p>[${escapeHtml(item.difficulty_name)}] · ${formatDate(item.played_at_ms)} · ${escapeHtml(item.player_name)}</p></div>
    </section>

    <section class="compare-grid">
      <article><span>Accuracy phân tích</span><strong>${summary.accuracy.toFixed(2)}%</strong><small class="${deltaClass(item.accuracy_delta)}">${signed(item.accuracy_delta, "%")} so với cùng cấu hình</small></article>
      <article><span>Timing trung bình</span><strong>${signed(summary.average_timing_error_ms, " ms", 1)}</strong><small class="${deltaClass(item.timing_delta, true)}">${signed(item.timing_delta, " ms", 1)} so với cùng cấu hình</small></article>
      <article><span>Sai lệch aim</span><strong>${formatNumber(summary.average_aim_error)} px</strong><small class="${deltaClass(item.aim_delta, true)}">${signed(item.aim_delta, " px", 1)} so với cùng cấu hình</small></article>
      <article><span>Lỗi miss</span><strong>${summary.miss}</strong><small class="${deltaClass(item.miss_delta, true)}">${signed(item.miss_delta, "", 0)} so với cùng cấu hình</small></article>
    </section>

    <section class="detail-grid trend-grid">
      <article class="panel trend-panel"><div class="panel-title"><div><h3>${item.attempt_count} lần chơi cùng cấu hình</h3></div><b>${summary.unstable_rate == null ? "—" : `UR ${summary.unstable_rate.toFixed(1)}`}</b></div>${renderTrend(item)}</article>
    </section>

    ${report.warnings.length ? `<section class="warnings"><strong>Giới hạn phân tích</strong><p>${report.warnings.map(escapeHtml).join(" · ")}</p></section>` : ""}

    <section class="detail-grid analysis-row">
      <article class="panel visual-panel"><div class="panel-title"><div><h3>Sai lệch object và input</h3></div><small>512 × 384 osu!px</small></div>${renderPlayfield(report)}<div class="legend"><span><i class="great"></i>Great</span><span><i class="ok"></i>Ok</span><span><i class="meh"></i>Meh</span><span><i class="miss"></i>Miss</span></div></article>
      <article class="panel insight-panel"><div class="panel-title"><div><h3>Chẩn đoán nhanh</h3></div></div>
        <div class="insight"><b>${summary.late_ratio == null ? "Chưa đủ dữ liệu timing" : summary.late_ratio > .6 ? "Có dấu hiệu bấm muộn" : "Chưa thấy lệch timing rõ rệt"}</b><p>${formatNumber(summary.late_ratio == null ? null : summary.late_ratio * 100, 0)}% input có offset dương; median ${formatNumber(summary.median_timing_error_ms)} ms.</p></div>
        <div class="insight"><b>${summary.average_aim_error == null ? "Chưa đủ dữ liệu aim" : "Sai lệch aim trung bình"}</b><p>${formatNumber(summary.average_aim_error)} osu!px; nên đọc cùng kích thước circle của beatmap.</p></div>
      </article>
    </section>

    <details class="technical-details">
      <summary>Chi tiết kỹ thuật</summary>
      <div class="technical-grid">
        <article class="panel metadata-panel"><div class="panel-title"><h3>Dữ liệu replay gốc</h3></div>
          <dl><div><dt>Score</dt><dd>${report.replay.total_score.toLocaleString()}</dd></div><div><dt>Combo</dt><dd>${report.replay.max_combo}×</dd></div><div><dt>300 / 100 / 50</dt><dd>${report.replay.count_300} / ${report.replay.count_100} / ${report.replay.count_50}</dd></div><div><dt>Client</dt><dd>${escapeHtml(report.replay.client_version || String(report.replay.game_version))}</dd></div></dl>
        </article>
        <section class="panel table-panel"><div class="panel-title"><div><h3>So sánh từng input</h3></div><small>Tối đa 300 object</small></div><div class="table-wrap"><table><thead><tr><th scope="col">#</th><th scope="col">Loại</th><th scope="col">Kết quả</th><th scope="col">Δt ms</th><th scope="col">Khoảng cách</th><th scope="col">Radius ratio</th><th scope="col">Nhận định</th><th scope="col">Tin cậy</th></tr></thead><tbody>${renderTable(report.objects)}</tbody></table></div></section>
      </div>
    </details>
  </div>`;
}

function render(): void {
  const monitor = dashboard?.monitor;
  const history = dashboard?.history ?? [];
  const beatmapGroups = groupHistoryByBeatmap(history);
  const selected = history.find((item) => item.id === selectedId);

  app.innerHTML = `<main class="shell">
    <section class="monitor-bar">
      <div class="monitor-copy"><span class="eyebrow">Nhập replay tự động</span><strong>Thư viện osu!lazer</strong><small>${monitor?.last_scan_ms ? `Quét lần cuối ${formatRelative(monitor.last_scan_ms)}` : "Đang lập chỉ mục lần đầu…"}</small><details class="source-details"><summary>Xem đường dẫn nguồn</summary><code>${escapeHtml(monitor?.root ?? "%APPDATA%\\osu\\files")}</code></details></div>
      <button id="rescan" class="secondary icon-button ${monitor?.scanning ? "scanning" : ""}" aria-label="${monitor?.scanning ? "Đang quét thư viện" : "Quét lại thư viện"}" title="${monitor?.scanning ? "Đang quét" : "Quét lại"}" ${monitor?.scanning ? "disabled" : ""}><span aria-hidden="true">↻</span></button>
    </section>

    ${errorMessage || monitor?.last_error ? `<div class="error-banner" role="alert">${escapeHtml(errorMessage || monitor?.last_error || "")}</div>` : ""}
    ${toastMessage ? `<div class="toast" role="status" aria-live="polite">${escapeHtml(toastMessage)}</div>` : ""}

    <nav class="tab-bar" role="tablist" aria-label="Điều hướng chính">
      <button id="tab-history" role="tab" aria-controls="tab-panel" aria-selected="${activeTab === "history"}" tabindex="${activeTab === "history" ? "0" : "-1"}" data-tab="history" class="${activeTab === "history" ? "active" : ""}">Lịch sử</button>
      <button id="tab-performance" role="tab" aria-controls="tab-panel" aria-selected="${activeTab === "performance"}" tabindex="${activeTab === "performance" ? "0" : "-1"}" data-tab="performance" class="${activeTab === "performance" ? "active" : ""}">Hiệu suất</button>
      <button id="tab-official" role="tab" aria-controls="tab-panel" aria-selected="${activeTab === "official"}" tabindex="${activeTab === "official" ? "0" : "-1"}" data-tab="official" class="${activeTab === "official" ? "active" : ""}">Score chính thức</button>
    </nav>

    <div id="tab-panel" role="tabpanel" aria-labelledby="tab-${activeTab}">
    ${activeTab === "history" ? `
    <section class="overview-grid compact-overview">
      <article><span>Replay 24 giờ</span><strong>${monitor?.recent_24h ?? "—"}</strong><small>Tự động ghi nhận</small></article>
      <article><span>Đang chờ map</span><strong>${monitor?.waiting_for_beatmap ?? "—"}</strong><small>Tự thử lại khi có map</small></article>
    </section>

    <section class="workspace">
      <aside class="history-panel">
        <div class="section-heading beatmap-heading"><div><span class="eyebrow">Thư viện beatmap</span><h2>${beatmapGroups.length} beatmap · ${history.length} replay</h2></div>
          <select id="beatmap-sort" aria-label="Sắp xếp beatmap">
            <option value="recent" ${beatmapSort === "recent" ? "selected" : ""}>Mới chơi</option>
            <option value="plays" ${beatmapSort === "plays" ? "selected" : ""}>Chơi nhiều</option>
            <option value="accuracy" ${beatmapSort === "accuracy" ? "selected" : ""}>Accuracy cao</option>
            <option value="title" ${beatmapSort === "title" ? "selected" : ""}>Tên A–Z</option>
          </select>
        </div>
        <div class="history-list">${history.length ? beatmapGroups.map(renderBeatmapGroup).join("") : `<div class="history-empty">${loading ? "Đang tìm replay trong kho lazer…" : "Chưa có replay ranked/approved đã được xác minh. Hãy đồng bộ score chính thức để cập nhật trạng thái beatmap."}</div>`}</div>
      </aside>
      <section class="detail-panel">${renderDetail(selected)}</section>
    </section>` : activeTab === "performance" ? renderPerformance() : renderOfficial()}
    </div>
  </main>`;

  document.querySelector("#rescan")?.addEventListener("click", rescan);
  document.querySelector<HTMLFormElement>("#official-config-form")?.addEventListener("submit", configureOfficialApi);
  document.querySelector("#official-sync")?.addEventListener("click", () => void syncOfficialScores());
  const tabElements = [...document.querySelectorAll<HTMLButtonElement>("[data-tab]")];
  tabElements.forEach((element, index) => {
    element.addEventListener("click", async () => {
      activeTab = element.dataset.tab as typeof activeTab;
      if (activeTab === "performance" && !performance) await loadPerformance();
      else if (activeTab === "official" && !officialDashboard) await loadOfficialDashboard();
      else render();
    });
    element.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      event.preventDefault();
      const direction = event.key === "ArrowRight" ? 1 : -1;
      tabElements[(index + direction + tabElements.length) % tabElements.length].click();
      window.requestAnimationFrame(() => document.querySelector<HTMLButtonElement>(`#tab-${activeTab}`)?.focus());
    });
  });
  document.querySelector<HTMLSelectElement>("#beatmap-sort")?.addEventListener("change", (event) => {
    beatmapSort = (event.currentTarget as HTMLSelectElement).value as typeof beatmapSort;
    render();
  });
  document.querySelectorAll<HTMLElement>("[data-beatmap-hash]").forEach((element) => {
    element.addEventListener("click", () => {
      const hash = element.dataset.beatmapHash!;
      if (expandedBeatmaps.has(hash)) expandedBeatmaps.delete(hash);
      else expandedBeatmaps.add(hash);
      render();
    });
  });
  document.querySelectorAll<HTMLElement>("[data-replay-id]").forEach((element) => {
    element.addEventListener("click", () => selectReplay(element.dataset.replayId!));
  });
  document.querySelector<HTMLSelectElement>("#performance-range")?.addEventListener("change", (event) => {
    performanceRange = Number((event.currentTarget as HTMLSelectElement).value);
    void loadPerformance();
  });
  document.querySelector<HTMLSelectElement>("#performance-beatmap")?.addEventListener("change", (event) => {
    performanceBeatmap = (event.currentTarget as HTMLSelectElement).value;
    void loadPerformance();
  });
}

async function loadOfficialStatus(): Promise<void> {
  try {
    officialStatus = await invoke<OfficialStatus>("get_official_status");
  } catch (error) {
    errorMessage = String(error);
  }
}

async function loadOfficialDashboard(): Promise<void> {
  try {
    officialDashboard = await invoke<OfficialDashboard>("get_official_dashboard", { limit: 300 });
    errorMessage = "";
  } catch (error) {
    errorMessage = String(error);
  }
  render();
}

async function configureOfficialApi(event: SubmitEvent): Promise<void> {
  event.preventDefault();
  const form = event.currentTarget as HTMLFormElement;
  const fields = new FormData(form);
  try {
    officialStatus = await invoke<OfficialStatus>("configure_official_api", {
      clientId: Number(fields.get("clientId")),
      clientSecret: String(fields.get("clientSecret") ?? ""),
      userId: Number(fields.get("userId")),
    });
    toastMessage = "Đã lưu cấu hình osu! API an toàn";
    errorMessage = "";
  } catch (error) {
    errorMessage = String(error);
  }
  render();
}

async function syncOfficialScores(limit = 20, announce = true): Promise<void> {
  if (syncingOfficial || !officialStatus?.configured) return;
  syncingOfficial = true;
  render();
  try {
    const result = await invoke<OfficialSyncResult>("sync_official_scores", { limit });
    officialStatus = result.status;
    if (announce) toastMessage = `Đã nhận ${result.fetched} score từ osu! official`;
    await loadOfficialDashboard();
    errorMessage = result.failed ? `${result.failed} score chưa đồng bộ được` : "";
  } catch (error) {
    errorMessage = String(error);
  } finally {
    syncingOfficial = false;
    render();
  }
}

async function loadPerformance(): Promise<void> {
  loadingPerformance = true;
  render();
  try {
    performance = await invoke<PerformanceDashboard>("get_performance_dashboard", {
      rangeDays: performanceRange,
      beatmapHash: performanceBeatmap || null,
    });
    errorMessage = "";
  } catch (error) {
    errorMessage = String(error);
  } finally {
    loadingPerformance = false;
    render();
  }
}

async function loadDashboard(selectNewest = false): Promise<void> {
  try {
    const previousNewest = dashboard?.history[0]?.id;
    dashboard = await invoke<SessionDashboard>("get_session_dashboard", { limit: 160 });
    const newest = dashboard.history[0];
    if (!selectedId || selectNewest || (newest && newest.id !== previousNewest)) {
      selectedId = newest?.id ?? null;
      if (selectedId) {
        expandedBeatmaps.add(newest.beatmap_hash);
        await loadReport(selectedId, false);
      }
    }
    errorMessage = "";
  } catch (error) {
    errorMessage = String(error);
  } finally {
    loading = false;
    render();
  }
}

async function loadReport(id: string, rerender = true): Promise<void> {
  loadingReport = true;
  if (rerender) render();
  try {
    report = await invoke<AnalysisReport | null>("get_session_report", { id });
  } catch (error) {
    report = null;
    errorMessage = String(error);
  } finally {
    loadingReport = false;
    if (rerender) render();
  }
}

async function selectReplay(id: string): Promise<void> {
  selectedId = id;
  const item = dashboard?.history.find((entry) => entry.id === id);
  if (item) expandedBeatmaps.add(item.beatmap_hash);
  report = null;
  await loadReport(id);
}

async function rescan(): Promise<void> {
  try {
    const started = await invoke<boolean>("rescan_library");
    if (started && dashboard) dashboard.monitor.scanning = true;
    render();
  } catch (error) {
    errorMessage = String(error);
    render();
  }
}

async function initialise(): Promise<void> {
  render();
  await listen("session-updated", async () => {
    toastMessage = "Đã đồng bộ dữ liệu replay mới";
    await loadDashboard(true);
    if (performance) await loadPerformance();
    window.setTimeout(() => { toastMessage = ""; render(); }, 3200);
  });
  await listen<boolean>("scan-state", (event) => {
    if (dashboard) dashboard.monitor.scanning = event.payload;
    render();
  });
  await listen<string>("monitor-error", (event) => {
    errorMessage = event.payload;
    render();
  });
  await Promise.all([loadDashboard(), loadOfficialStatus()]);
  render();
  window.setInterval(() => {
    if (dashboard?.monitor.scanning) void loadDashboard(false);
  }, 2000);
}

void initialise();

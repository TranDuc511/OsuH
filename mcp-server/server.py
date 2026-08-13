#!/usr/bin/env python3
"""Read-only MCP server for the osu! Session Lens SQLite database."""

from __future__ import annotations

import json
import math
import os
import sqlite3
import sys
import time
from contextlib import closing
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Callable


SERVER_NAME = "osu-hub"
SERVER_VERSION = "0.1.0"
SUPPORTED_PROTOCOLS = ("2025-11-25", "2025-06-18", "2024-11-05")
DEFAULT_DB_PATH = Path(os.environ.get("APPDATA", "")) / "app.osuhub.sessionlens" / "session-lens.sqlite3"
SERVER_INSTRUCTIONS = (
    "This server provides read-only, privacy-minimized analysis of a local osu! Session Lens database. "
    "Start with get_library_overview or compare_performance_periods. Use list_beatmaps to resolve a "
    "beatmap hash, then get_recent_replays and get_replay_diagnostics for drill-down. Never infer raw "
    "cursor paths or player identity: those fields are intentionally unavailable. Tool output is bounded; "
    "narrow the time range or beatmap when more detail is needed."
)


def tool(
    name: str,
    title: str,
    description: str,
    input_schema: dict[str, Any],
) -> dict[str, Any]:
    return {
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": input_schema,
        "annotations": {
            "title": title,
            "readOnlyHint": True,
            "destructiveHint": False,
            "idempotentHint": True,
            "openWorldHint": False,
        },
    }


TOOLS = [
    tool(
        "get_library_overview",
        "Get osu! library overview",
        "Return database health, record counts, analyzed date range, and compact all-time performance metrics.",
        {"type": "object", "properties": {}, "additionalProperties": False},
    ),
    tool(
        "compare_performance_periods",
        "Compare performance periods",
        "Compare a recent window with the equally sized preceding window. Positive deltas mean current minus previous; lower is usually better for timing error, unstable rate, aim error, and misses.",
        {
            "type": "object",
            "properties": {
                "days": {"type": "integer", "minimum": 1, "maximum": 3650, "default": 30},
                "beatmap_hash": {"type": "string", "minLength": 1, "maxLength": 128},
            },
            "additionalProperties": False,
        },
    ),
    tool(
        "get_performance_trend",
        "Get performance trend",
        "Return bounded daily, weekly, or monthly aggregate performance points for trend analysis.",
        {
            "type": "object",
            "properties": {
                "days": {"type": "integer", "minimum": 1, "maximum": 3650, "default": 90},
                "granularity": {"type": "string", "enum": ["day", "week", "month"], "default": "day"},
                "beatmap_hash": {"type": "string", "minLength": 1, "maxLength": 128},
            },
            "additionalProperties": False,
        },
    ),
    tool(
        "list_beatmaps",
        "List analyzed beatmaps",
        "Search and rank beatmaps with replay counts, latest play time, and aggregate performance.",
        {
            "type": "object",
            "properties": {
                "search": {"type": "string", "maxLength": 120, "default": ""},
                "days": {"type": "integer", "minimum": 1, "maximum": 3650},
                "min_replays": {"type": "integer", "minimum": 1, "maximum": 10000, "default": 1},
                "sort_by": {"type": "string", "enum": ["recent", "replays", "accuracy"], "default": "recent"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 25},
            },
            "additionalProperties": False,
        },
    ),
    tool(
        "get_recent_replays",
        "Get recent replay summaries",
        "Return privacy-minimized replay summaries. Replay IDs can be passed to get_replay_diagnostics.",
        {
            "type": "object",
            "properties": {
                "days": {"type": "integer", "minimum": 1, "maximum": 3650, "default": 30},
                "beatmap_hash": {"type": "string", "minLength": 1, "maxLength": 128},
                "limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 25},
            },
            "additionalProperties": False,
        },
    ),
    tool(
        "get_replay_diagnostics",
        "Get replay diagnostics",
        "Return one replay's summary plus the highest-severity analyzed hit objects. Raw frames, cursor paths, source paths, and player identity are excluded.",
        {
            "type": "object",
            "properties": {
                "replay_id": {"type": "string", "minLength": 1, "maxLength": 128},
                "top_n": {"type": "integer", "minimum": 1, "maximum": 50, "default": 20},
            },
            "required": ["replay_id"],
            "additionalProperties": False,
        },
    ),
    tool(
        "get_official_scores",
        "Get official osu! scores",
        "Return official score aggregates and a bounded recent score list without raw API payloads or user identity.",
        {
            "type": "object",
            "properties": {
                "limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 25},
            },
            "additionalProperties": False,
        },
    ),
]


class ToolError(Exception):
    """An expected error that should be returned as an MCP tool error."""


def db_path() -> Path:
    configured = os.environ.get("OSU_HUB_DB_PATH")
    path = Path(configured).expanduser() if configured else DEFAULT_DB_PATH
    path = path.resolve()
    if not path.is_file():
        raise ToolError(
            f"OSU Hub database not found at {path}. Set OSU_HUB_DB_PATH to session-lens.sqlite3."
        )
    return path


def connect() -> sqlite3.Connection:
    path = db_path()
    connection = sqlite3.connect(f"{path.as_uri()}?mode=ro", uri=True, timeout=5.0)
    connection.row_factory = sqlite3.Row
    connection.execute("PRAGMA query_only=ON")
    connection.execute("PRAGMA busy_timeout=5000")
    return connection


def now_ms() -> int:
    return int(time.time() * 1000)


def iso_time(value: Any) -> str | None:
    if value is None:
        return None
    try:
        return datetime.fromtimestamp(int(value) / 1000, tz=timezone.utc).isoformat().replace("+00:00", "Z")
    except (OSError, OverflowError, TypeError, ValueError):
        return None


def integer_argument(arguments: dict[str, Any], name: str, default: int, minimum: int, maximum: int) -> int:
    value = arguments.get(name, default)
    if isinstance(value, bool) or not isinstance(value, int) or not minimum <= value <= maximum:
        raise ToolError(f"{name} must be an integer from {minimum} to {maximum}")
    return value


def optional_text(arguments: dict[str, Any], name: str, maximum: int) -> str | None:
    value = arguments.get(name)
    if value is None:
        return None
    if not isinstance(value, str) or not value.strip() or len(value) > maximum:
        raise ToolError(f"{name} must be a non-empty string with at most {maximum} characters")
    return value.strip()


def safe_json(value: Any) -> Any:
    if isinstance(value, sqlite3.Row):
        return {key: safe_json(value[key]) for key in value.keys()}
    if isinstance(value, dict):
        return {str(key): safe_json(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [safe_json(item) for item in value]
    if isinstance(value, float):
        return round(value, 4) if math.isfinite(value) else None
    return value


def parse_json_list(value: Any) -> list[Any]:
    if not isinstance(value, str):
        return []
    try:
        parsed = json.loads(value)
        return parsed if isinstance(parsed, list) else []
    except json.JSONDecodeError:
        return []


METRIC_COLUMNS = (
    "replay_count",
    "beatmap_count",
    "accuracy",
    "timing_bias_ms",
    "absolute_timing_error_ms",
    "unstable_rate",
    "aim_error",
    "miss_per_replay",
)


def metric_summary(connection: sqlite3.Connection, start_ms: int, end_ms: int, beatmap_hash: str | None) -> dict[str, Any]:
    row = connection.execute(
        """
        SELECT COUNT(*) AS replay_count,
               COUNT(DISTINCT beatmap_hash) AS beatmap_count,
               AVG(analysis_accuracy) AS accuracy,
               AVG(average_timing_error_ms) AS timing_bias_ms,
               AVG(ABS(average_timing_error_ms)) AS absolute_timing_error_ms,
               AVG(unstable_rate) AS unstable_rate,
               AVG(average_aim_error) AS aim_error,
               AVG(CAST(analysis_miss AS REAL)) AS miss_per_replay
        FROM replays
        WHERE status='analyzed' AND played_at_ms >= ?1 AND played_at_ms < ?2
          AND (?3 IS NULL OR beatmap_hash=?3)
        """,
        (start_ms, end_ms, beatmap_hash),
    ).fetchone()
    return safe_json(row)


def get_library_overview(_: dict[str, Any]) -> dict[str, Any]:
    path = db_path()
    with closing(connect()) as connection:
        counts = {
            table: connection.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]
            for table in ("beatmaps", "replays", "official_scores")
        }
        statuses = {
            row["status"]: row["count"]
            for row in connection.execute(
                "SELECT status, COUNT(*) AS count FROM replays GROUP BY status ORDER BY count DESC"
            )
        }
        date_range = connection.execute(
            "SELECT MIN(played_at_ms) AS first_played_at_ms, MAX(played_at_ms) AS last_played_at_ms FROM replays"
        ).fetchone()
        metrics = metric_summary(connection, 0, 9_223_372_036_854_775_807, None)
    return {
        "database": {"size_bytes": path.stat().st_size, "read_only": True},
        "counts": counts,
        "replay_statuses": statuses,
        "date_range": {
            "first_played_at_ms": date_range["first_played_at_ms"],
            "first_played_at": iso_time(date_range["first_played_at_ms"]),
            "last_played_at_ms": date_range["last_played_at_ms"],
            "last_played_at": iso_time(date_range["last_played_at_ms"]),
        },
        "all_time_metrics": metrics,
        "privacy": {
            "excluded": ["source paths", "player names", "raw replay frames", "raw official API JSON"]
        },
    }


def compare_performance_periods(arguments: dict[str, Any]) -> dict[str, Any]:
    days = integer_argument(arguments, "days", 30, 1, 3650)
    beatmap_hash = optional_text(arguments, "beatmap_hash", 128)
    end = now_ms()
    window = days * 86_400_000
    current_start = end - window
    previous_start = current_start - window
    with closing(connect()) as connection:
        current = metric_summary(connection, current_start, end + 1, beatmap_hash)
        previous = metric_summary(connection, previous_start, current_start, beatmap_hash)
    deltas: dict[str, Any] = {}
    for name in METRIC_COLUMNS:
        current_value = current.get(name)
        previous_value = previous.get(name)
        deltas[name] = (
            safe_json(current_value - previous_value)
            if isinstance(current_value, (int, float)) and isinstance(previous_value, (int, float))
            else None
        )
    return {
        "days_per_period": days,
        "beatmap_hash": beatmap_hash,
        "current_period": {
            "start": iso_time(current_start),
            "end": iso_time(end),
            "metrics": current,
        },
        "previous_period": {
            "start": iso_time(previous_start),
            "end": iso_time(current_start),
            "metrics": previous,
        },
        "delta_current_minus_previous": deltas,
        "interpretation": {
            "higher_is_better": ["accuracy"],
            "lower_is_usually_better": [
                "absolute_timing_error_ms",
                "unstable_rate",
                "aim_error",
                "miss_per_replay",
            ],
            "timing_bias_ms": "Signed value: negative is early, positive is late, closer to zero is better.",
        },
    }


def get_performance_trend(arguments: dict[str, Any]) -> dict[str, Any]:
    days = integer_argument(arguments, "days", 90, 1, 3650)
    granularity = arguments.get("granularity", "day")
    if granularity not in {"day", "week", "month"}:
        raise ToolError("granularity must be day, week, or month")
    beatmap_hash = optional_text(arguments, "beatmap_hash", 128)
    if granularity == "day" and days > 500:
        raise ToolError("day granularity is limited to 500 days; use week or month")
    bucket_sql = {
        "day": "strftime('%Y-%m-%d', played_at_ms / 1000, 'unixepoch', 'localtime')",
        "week": "strftime('%Y-W%W', played_at_ms / 1000, 'unixepoch', 'localtime')",
        "month": "strftime('%Y-%m', played_at_ms / 1000, 'unixepoch', 'localtime')",
    }[granularity]
    start = now_ms() - days * 86_400_000
    query = f"""
        SELECT {bucket_sql} AS period,
               COUNT(*) AS replay_count,
               COUNT(DISTINCT beatmap_hash) AS beatmap_count,
               AVG(analysis_accuracy) AS accuracy,
               AVG(average_timing_error_ms) AS timing_bias_ms,
               AVG(ABS(average_timing_error_ms)) AS absolute_timing_error_ms,
               AVG(unstable_rate) AS unstable_rate,
               AVG(average_aim_error) AS aim_error,
               AVG(CAST(analysis_miss AS REAL)) AS miss_per_replay
        FROM replays
        WHERE status='analyzed' AND played_at_ms >= ?1
          AND (?2 IS NULL OR beatmap_hash=?2)
        GROUP BY period ORDER BY period ASC LIMIT 500
    """
    with closing(connect()) as connection:
        points = [safe_json(row) for row in connection.execute(query, (start, beatmap_hash))]
    return {
        "days": days,
        "granularity": granularity,
        "beatmap_hash": beatmap_hash,
        "point_count": len(points),
        "points": points,
    }


def list_beatmaps(arguments: dict[str, Any]) -> dict[str, Any]:
    search = arguments.get("search", "")
    if not isinstance(search, str) or len(search) > 120:
        raise ToolError("search must be a string with at most 120 characters")
    days = arguments.get("days")
    if days is not None:
        days = integer_argument(arguments, "days", 30, 1, 3650)
    min_replays = integer_argument(arguments, "min_replays", 1, 1, 10000)
    limit = integer_argument(arguments, "limit", 25, 1, 100)
    sort_by = arguments.get("sort_by", "recent")
    order_sql = {
        "recent": "last_played_at_ms DESC",
        "replays": "replay_count DESC, last_played_at_ms DESC",
        "accuracy": "accuracy DESC, replay_count DESC",
    }.get(sort_by)
    if order_sql is None:
        raise ToolError("sort_by must be recent, replays, or accuracy")
    start = 0 if days is None else now_ms() - days * 86_400_000
    pattern = f"%{search.strip()}%"
    query = f"""
        SELECT r.beatmap_hash AS hash,
               COALESCE(b.title, 'Unknown beatmap') AS title,
               COALESCE(b.artist, '') AS artist,
               COALESCE(b.difficulty_name, '') AS difficulty_name,
               COUNT(*) AS replay_count,
               MAX(r.played_at_ms) AS last_played_at_ms,
               AVG(r.analysis_accuracy) AS accuracy,
               AVG(r.unstable_rate) AS unstable_rate,
               AVG(r.average_aim_error) AS aim_error,
               AVG(CAST(r.analysis_miss AS REAL)) AS miss_per_replay
        FROM replays r LEFT JOIN beatmaps b ON b.hash=r.beatmap_hash
        WHERE r.status='analyzed' AND r.played_at_ms >= ?1
          AND (?2='' OR b.title LIKE ?3 OR b.artist LIKE ?3 OR b.difficulty_name LIKE ?3 OR r.beatmap_hash LIKE ?3)
        GROUP BY r.beatmap_hash
        HAVING COUNT(*) >= ?4
        ORDER BY {order_sql} LIMIT ?5
    """
    with closing(connect()) as connection:
        rows = []
        for row in connection.execute(query, (start, search.strip(), pattern, min_replays, limit)):
            item = safe_json(row)
            item["last_played_at"] = iso_time(item["last_played_at_ms"])
            rows.append(item)
    return {"filters": {"search": search, "days": days, "min_replays": min_replays}, "count": len(rows), "beatmaps": rows}


def get_recent_replays(arguments: dict[str, Any]) -> dict[str, Any]:
    days = integer_argument(arguments, "days", 30, 1, 3650)
    limit = integer_argument(arguments, "limit", 25, 1, 100)
    beatmap_hash = optional_text(arguments, "beatmap_hash", 128)
    start = now_ms() - days * 86_400_000
    query = """
        SELECT r.id, r.played_at_ms, r.beatmap_hash,
               COALESCE(b.title, 'Unknown beatmap') AS title,
               COALESCE(b.artist, '') AS artist,
               COALESCE(b.difficulty_name, '') AS difficulty_name,
               r.mod_names_json, r.total_score, r.max_combo, r.official_accuracy,
               r.analysis_accuracy, r.average_timing_error_ms AS timing_bias_ms,
               r.unstable_rate, r.average_aim_error AS aim_error, r.analysis_miss AS miss,
               r.status
        FROM replays r LEFT JOIN beatmaps b ON b.hash=r.beatmap_hash
        WHERE r.played_at_ms >= ?1 AND (?2 IS NULL OR r.beatmap_hash=?2)
        ORDER BY r.played_at_ms DESC LIMIT ?3
    """
    with closing(connect()) as connection:
        rows = []
        for row in connection.execute(query, (start, beatmap_hash, limit)):
            item = safe_json(row)
            item["played_at"] = iso_time(item["played_at_ms"])
            item["mods"] = parse_json_list(item.pop("mod_names_json", "[]"))
            rows.append(item)
    return {"days": days, "beatmap_hash": beatmap_hash, "count": len(rows), "replays": rows}


def object_severity(item: dict[str, Any]) -> float:
    judgement = str(item.get("judgement", "")).lower()
    diagnosis = str(item.get("diagnosis", "")).lower()
    miss = 10.0 if judgement == "miss" or "miss" in diagnosis else 0.0
    timing = abs(float(item.get("realtime_timing_error_ms") or item.get("timing_error_ms") or 0.0)) / 75.0
    distance = abs(float(item.get("normalized_distance") or 0.0))
    return miss + min(timing, 4.0) + min(distance, 4.0)


def get_replay_diagnostics(arguments: dict[str, Any]) -> dict[str, Any]:
    replay_id = optional_text(arguments, "replay_id", 128)
    if replay_id is None:
        raise ToolError("replay_id is required")
    top_n = integer_argument(arguments, "top_n", 20, 1, 50)
    with closing(connect()) as connection:
        row = connection.execute(
            """
            SELECT r.id, r.played_at_ms, r.beatmap_hash,
                   COALESCE(b.title, 'Unknown beatmap') AS title,
                   COALESCE(b.artist, '') AS artist,
                   COALESCE(b.difficulty_name, '') AS difficulty_name,
                   r.mod_names_json, r.total_score, r.max_combo, r.official_accuracy,
                   r.analysis_accuracy, r.average_timing_error_ms AS timing_bias_ms,
                   r.unstable_rate, r.average_aim_error AS aim_error, r.analysis_miss AS miss,
                   r.status, r.error, r.report_json
            FROM replays r LEFT JOIN beatmaps b ON b.hash=r.beatmap_hash
            WHERE r.id=?1
            """,
            (replay_id,),
        ).fetchone()
    if row is None:
        raise ToolError(f"Replay {replay_id!r} was not found")
    replay = safe_json(row)
    report_json = replay.pop("report_json", None)
    replay["played_at"] = iso_time(replay["played_at_ms"])
    replay["mods"] = parse_json_list(replay.pop("mod_names_json", "[]"))
    if not report_json:
        return {"replay": replay, "analysis_available": False, "top_objects": []}
    try:
        report = json.loads(report_json)
    except json.JSONDecodeError as error:
        raise ToolError(f"Stored report JSON is invalid: {error}") from error
    objects = report.get("objects", []) if isinstance(report, dict) else []
    if not isinstance(objects, list):
        objects = []
    selected = sorted(
        (item for item in objects if isinstance(item, dict)),
        key=object_severity,
        reverse=True,
    )[:top_n]
    allowed_fields = (
        "index",
        "object_type",
        "target_time",
        "timing_error_ms",
        "realtime_timing_error_ms",
        "distance_error",
        "normalized_distance",
        "longitudinal_error",
        "lateral_error",
        "judgement",
        "diagnosis",
        "confidence",
    )
    top_objects = []
    for item in selected:
        compact = {field: item.get(field) for field in allowed_fields}
        compact["severity_score"] = object_severity(item)
        top_objects.append(safe_json(compact))
    return {
        "replay": replay,
        "analysis_available": True,
        "summary": safe_json(report.get("summary", {})),
        "clock_rate": safe_json(report.get("clock_rate")),
        "warnings": safe_json(report.get("warnings", [])),
        "object_count": len(objects),
        "top_objects": top_objects,
        "severity_note": "Ranking prioritizes misses, then large timing and normalized aim errors; it is diagnostic ordering, not an osu! score.",
    }


def get_official_scores(arguments: dict[str, Any]) -> dict[str, Any]:
    limit = integer_argument(arguments, "limit", 25, 1, 100)
    with closing(connect()) as connection:
        summary = safe_json(
            connection.execute(
                """
                SELECT COUNT(*) AS score_count, AVG(pp) AS average_pp, MAX(pp) AS best_pp,
                       AVG(accuracy) AS average_accuracy, AVG(star_rating) AS average_star_rating,
                       AVG(CAST(miss AS REAL)) AS average_miss
                FROM official_scores
                """
            ).fetchone()
        )
        rows = []
        for row in connection.execute(
            """
            SELECT score_id,
                   COALESCE(json_extract(raw_json, '$.beatmapset.artist'), 'Unknown artist') AS artist,
                   COALESCE(json_extract(raw_json, '$.beatmapset.title'), 'Unknown title') AS title,
                   COALESCE(json_extract(raw_json, '$.beatmap.version'), '') AS difficulty_name,
                   pp, accuracy, max_combo, miss, star_rating, ranked_status, mods_json, played_at
            FROM official_scores ORDER BY played_at DESC LIMIT ?1
            """,
            (limit,),
        ):
            item = safe_json(row)
            item["mods"] = parse_json_list(item.pop("mods_json", "[]"))
            rows.append(item)
    return {"summary": summary, "count": len(rows), "scores": rows}


HANDLERS: dict[str, Callable[[dict[str, Any]], dict[str, Any]]] = {
    "get_library_overview": get_library_overview,
    "compare_performance_periods": compare_performance_periods,
    "get_performance_trend": get_performance_trend,
    "list_beatmaps": list_beatmaps,
    "get_recent_replays": get_recent_replays,
    "get_replay_diagnostics": get_replay_diagnostics,
    "get_official_scores": get_official_scores,
}


def send(payload: dict[str, Any]) -> None:
    sys.stdout.write(json.dumps(payload, ensure_ascii=False, separators=(",", ":")) + "\n")
    sys.stdout.flush()


def result(request_id: Any, value: Any) -> None:
    send({"jsonrpc": "2.0", "id": request_id, "result": value})


def error(request_id: Any, code: int, message: str, data: Any = None) -> None:
    body: dict[str, Any] = {"code": code, "message": message}
    if data is not None:
        body["data"] = data
    send({"jsonrpc": "2.0", "id": request_id, "error": body})


def handle(message: dict[str, Any]) -> None:
    request_id = message.get("id")
    method = message.get("method")
    params = message.get("params") or {}
    if request_id is None:
        return
    if method == "initialize":
        requested = params.get("protocolVersion")
        protocol = requested if requested in SUPPORTED_PROTOCOLS else SUPPORTED_PROTOCOLS[-1]
        result(
            request_id,
            {
                "protocolVersion": protocol,
                "capabilities": {"tools": {"listChanged": False}},
                "serverInfo": {"name": SERVER_NAME, "version": SERVER_VERSION},
                "instructions": SERVER_INSTRUCTIONS,
            },
        )
    elif method == "ping":
        result(request_id, {})
    elif method == "tools/list":
        result(request_id, {"tools": TOOLS})
    elif method == "tools/call":
        name = params.get("name")
        arguments = params.get("arguments") or {}
        if name not in HANDLERS:
            error(request_id, -32602, f"Unknown tool: {name}")
            return
        if not isinstance(arguments, dict):
            error(request_id, -32602, "Tool arguments must be an object")
            return
        try:
            output = safe_json(HANDLERS[name](arguments))
            result(
                request_id,
                {
                    "content": [{"type": "text", "text": json.dumps(output, ensure_ascii=False, indent=2)}],
                    "structuredContent": output,
                    "isError": False,
                },
            )
        except (ToolError, sqlite3.Error) as exc:
            output = {"error": str(exc), "tool": name}
            result(
                request_id,
                {
                    "content": [{"type": "text", "text": json.dumps(output, ensure_ascii=False)}],
                    "structuredContent": output,
                    "isError": True,
                },
            )
        except Exception as exc:  # Keep protocol alive without exposing a traceback to the model.
            print(f"Unexpected tool error in {name}: {exc}", file=sys.stderr)
            output = {"error": "Unexpected server error", "tool": name}
            result(
                request_id,
                {
                    "content": [{"type": "text", "text": json.dumps(output)}],
                    "structuredContent": output,
                    "isError": True,
                },
            )
    else:
        error(request_id, -32601, f"Method not found: {method}")


def main() -> int:
    # MCP STDIO is UTF-8. Windows otherwise inherits a legacy console code page
    # when the process is launched through PowerShell or another host.
    for stream in (sys.stdin, sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if reconfigure is not None:
            reconfigure(encoding="utf-8")
    for line in sys.stdin:
        if not line.strip():
            continue
        try:
            message = json.loads(line)
            if not isinstance(message, dict):
                raise ValueError("JSON-RPC message must be an object")
            handle(message)
        except (json.JSONDecodeError, ValueError) as exc:
            error(None, -32700, "Parse error", str(exc))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

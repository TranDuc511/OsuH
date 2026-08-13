from __future__ import annotations

import importlib.util
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path


SERVER_PATH = Path(__file__).with_name("server.py")
SPEC = importlib.util.spec_from_file_location("osu_hub_mcp_server", SERVER_PATH)
assert SPEC and SPEC.loader
SERVER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(SERVER)


class ServerTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temp_dir = tempfile.TemporaryDirectory()
        self.db = Path(self.temp_dir.name) / "session-lens.sqlite3"
        now = int(time.time() * 1000)
        previous = now - 15 * 86_400_000
        report = {
            "summary": {
                "accuracy": 96.5,
                "great": 2,
                "ok": 1,
                "meh": 0,
                "miss": 1,
                "average_timing_error_ms": 4.0,
                "median_timing_error_ms": 3.0,
                "unstable_rate": 88.0,
                "average_aim_error": 14.0,
                "late_ratio": 0.6,
                "analyzed_objects": 3,
            },
            "objects": [
                {
                    "index": 1,
                    "object_type": "Circle",
                    "target_time": 1000.0,
                    "timing_error_ms": 12.0,
                    "realtime_timing_error_ms": 12.0,
                    "distance_error": 5.0,
                    "normalized_distance": 0.15,
                    "longitudinal_error": 1.0,
                    "lateral_error": 2.0,
                    "judgement": "Great",
                    "diagnosis": "Stable",
                    "confidence": 0.9,
                },
                {
                    "index": 2,
                    "object_type": "Circle",
                    "target_time": 2000.0,
                    "timing_error_ms": 250.0,
                    "realtime_timing_error_ms": 250.0,
                    "distance_error": 75.0,
                    "normalized_distance": 2.2,
                    "longitudinal_error": -20.0,
                    "lateral_error": 30.0,
                    "judgement": "Miss",
                    "diagnosis": "Late miss",
                    "confidence": 0.95,
                },
            ],
            "warnings": ["Cảnh báo thử nghiệm với dữ liệu tiếng Việt"],
            "clock_rate": 1.0,
        }
        official_raw = {"beatmapset": {"artist": "Artist", "title": "Title"}, "beatmap": {"version": "Insane"}}
        connection = sqlite3.connect(self.db)
        connection.executescript(
            """
            CREATE TABLE beatmaps (
                hash TEXT PRIMARY KEY, title TEXT, artist TEXT, difficulty_name TEXT
            );
            CREATE TABLE replays (
                id TEXT PRIMARY KEY, source_path TEXT, player_name TEXT, played_at_ms INTEGER,
                beatmap_hash TEXT, mod_names_json TEXT, total_score INTEGER, max_combo INTEGER,
                official_accuracy REAL, analysis_accuracy REAL, average_timing_error_ms REAL,
                unstable_rate REAL, average_aim_error REAL, analysis_miss INTEGER,
                status TEXT, error TEXT, report_json TEXT
            );
            CREATE TABLE official_scores (
                score_id TEXT PRIMARY KEY, pp REAL, accuracy REAL, max_combo INTEGER,
                miss INTEGER, star_rating REAL, ranked_status TEXT, mods_json TEXT,
                played_at TEXT, raw_json TEXT
            );
            """
        )
        connection.execute("INSERT INTO beatmaps VALUES ('map-1','Title','Artist','Insane')")
        connection.executemany(
            """INSERT INTO replays VALUES (
                ?, 'private-path', 'private-player', ?, 'map-1', '[\"HD\"]', 1000000, 500,
                97.0, ?, ?, ?, ?, ?, 'analyzed', NULL, ?
            )""",
            [
                ("recent-1", now - 1_000, 96.5, 4.0, 88.0, 14.0, 1, json.dumps(report)),
                ("recent-2", now - 2_000, 97.5, -2.0, 82.0, 12.0, 0, json.dumps(report)),
                ("previous-1", previous, 94.0, 9.0, 105.0, 20.0, 3, json.dumps(report)),
            ],
        )
        connection.execute(
            "INSERT INTO official_scores VALUES ('score-1',200.5,0.98,600,1,5.4,'ranked','[\"HD\"]','2026-01-01T00:00:00Z',?)",
            (json.dumps(official_raw),),
        )
        connection.commit()
        connection.close()
        self.old_db = os.environ.get("OSU_HUB_DB_PATH")
        os.environ["OSU_HUB_DB_PATH"] = str(self.db)

    def tearDown(self) -> None:
        if self.old_db is None:
            os.environ.pop("OSU_HUB_DB_PATH", None)
        else:
            os.environ["OSU_HUB_DB_PATH"] = self.old_db
        self.temp_dir.cleanup()

    def test_tools_are_read_only_and_privacy_minimized(self) -> None:
        self.assertTrue(all(item["annotations"]["readOnlyHint"] for item in SERVER.TOOLS))
        overview = SERVER.get_library_overview({})
        self.assertEqual(overview["counts"]["replays"], 3)
        recent = SERVER.get_recent_replays({"days": 10, "limit": 10})
        self.assertEqual(recent["count"], 2)
        serialized = json.dumps(recent)
        self.assertNotIn("private-player", serialized)
        self.assertNotIn("private-path", serialized)

    def test_period_comparison_and_diagnostics(self) -> None:
        comparison = SERVER.compare_performance_periods({"days": 10, "beatmap_hash": "map-1"})
        self.assertEqual(comparison["current_period"]["metrics"]["replay_count"], 2)
        self.assertEqual(comparison["previous_period"]["metrics"]["replay_count"], 1)
        diagnostics = SERVER.get_replay_diagnostics({"replay_id": "recent-1", "top_n": 1})
        self.assertEqual(diagnostics["top_objects"][0]["judgement"], "Miss")
        self.assertNotIn("target_x", diagnostics["top_objects"][0])

    def test_json_rpc_stdio_handshake_and_tool_call(self) -> None:
        env = os.environ.copy()
        requests = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
            {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "get_library_overview", "arguments": {}}},
        ]
        process = subprocess.run(
            [sys.executable, str(SERVER_PATH)],
            input="".join(json.dumps(item) + "\n" for item in requests),
            text=True,
            capture_output=True,
            env=env,
            check=True,
            timeout=10,
        )
        responses = [json.loads(line) for line in process.stdout.splitlines()]
        self.assertEqual([item["id"] for item in responses], [1, 2, 3])
        self.assertEqual(responses[0]["result"]["serverInfo"]["name"], "osu-hub")
        self.assertEqual(len(responses[1]["result"]["tools"]), 7)
        self.assertFalse(responses[2]["result"]["isError"])


if __name__ == "__main__":
    unittest.main()

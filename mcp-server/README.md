# OSU Hub MCP server

MCP STDIO server chỉ đọc cho database `session-lens.sqlite3`. Server dùng Python standard library, không cần cài package và không gọi mạng.

## Tools

- `get_library_overview`: số lượng beatmap/replay/official score, trạng thái và metric toàn thời gian.
- `compare_performance_periods`: so sánh một khoảng gần đây với khoảng liền trước.
- `get_performance_trend`: xu hướng theo ngày, tuần hoặc tháng.
- `list_beatmaps`: tìm và xếp hạng beatmap đã phân tích.
- `get_recent_replays`: danh sách replay tóm tắt để lấy `replay_id`.
- `get_replay_diagnostics`: summary và tối đa 50 object lỗi nặng của một replay.
- `get_official_scores`: metric và danh sách score official đã đồng bộ.

Không có tool chạy SQL tùy ý. Kết quả không chứa `source_path`, tên người chơi, raw replay frames, tọa độ cursor thô hoặc `raw_json` từ osu! API.

## Kiểm thử

```powershell
python -m unittest mcp-server/test_server.py -v
```

## Cài vào Codex

Chạy script cài đặt từ repository:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\mcp-server\install.ps1
```

Script đăng ký một STDIO server tên `osu-hub` bằng `codex mcp add`. Khởi động lại Codex sau khi cài và dùng `/mcp` để kiểm tra.

Nếu database nằm ở nơi khác:

```powershell
.\mcp-server\install.ps1 -DatabasePath "D:\data\session-lens.sqlite3"
```

Cấu hình tương đương trong `config.toml`:

```toml
[mcp_servers.osu-hub]
command = "python"
args = ["mcp-server/server.py"]
cwd = "C:\\Users\\Admin\\Documents\\OSU-hub"
startup_timeout_sec = 10
tool_timeout_sec = 60
default_tools_approval_mode = "auto"

[mcp_servers.osu-hub.env]
OSU_HUB_DB_PATH = "C:\\Users\\Admin\\AppData\\Roaming\\app.osuhub.sessionlens\\session-lens.sqlite3"
```

## Gợi ý câu hỏi

- “So sánh performance 30 ngày gần đây với 30 ngày trước và chỉ ra thay đổi đáng tin nhất.”
- “Tìm các beatmap chơi ít nhất 10 lần nhưng aim error vẫn cao.”
- “Lấy replay gần nhất của beatmap này và phân tích các object miss nặng nhất.”
- “Xem xu hướng UR theo tuần trong 6 tháng qua, có dấu hiệu cải thiện không?”

## Chạy thủ công

Codex sẽ tự khởi động server. Khi cần debug giao thức, có thể chạy:

```powershell
$env:OSU_HUB_DB_PATH = "$env:APPDATA\app.osuhub.sessionlens\session-lens.sqlite3"
python .\mcp-server\server.py
```

STDOUT chỉ dành cho JSON-RPC; thông báo debug được ghi vào STDERR.

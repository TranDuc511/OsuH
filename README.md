# osu! Session Lens MVP

Ứng dụng Windows gọn nhẹ để so sánh input trong replay osu!lazer với timing và vị trí hit object của beatmap.

## Phạm vi MVP

- Tự động theo dõi kho file osu!lazer, nhập beatmap/replay mới và lưu lịch sử SQLite.
- Beatmap được parse một lần và tái sử dụng cho mọi replay cùng hash.
- Phân tích osu!standard: circle và slider head.
- Hỗ trợ các mod legacy phổ biến: EZ, HR, DT, NC và HT.
- Hiển thị accuracy tái dựng, timing error, unstable rate, aim error, overaim/underaim và bảng từng object.
- Tab Performance tổng hợp tiến bộ theo thời gian và theo beatmap.
- Tab Official độc lập đồng bộ recent/best scores qua osu! API v2; mặc định app vẫn chạy offline.
- Các score trên beatmap unranked không được đồng bộ hoặc tính vào thống kê Official.
- Lịch sử và Performance local chỉ tính replay trên beatmap `ranked` hoặc `approved`; replay khác vẫn được lưu nhưng bị ẩn khỏi số liệu. Cần đồng bộ Official để xác minh trạng thái beatmap.

MVP chưa chạy toàn bộ `DrawableRuleset` của lazer, chưa áp dụng stacking và chưa phân tích slider tracking/tick/repeat. UI luôn hiển thị các giới hạn này cùng kết quả.

## Sử dụng

1. Mở Session Lens; app tự tìm `%APPDATA%\osu\files` và lập chỉ mục dữ liệu lazer.
2. Chơi xong một beatmap; replay mới sẽ tự xuất hiện trong lịch sử.
3. Mở replay để xem timing error, sai lệch vị trí, overaim/underaim và kết quả từng object.

## Dữ liệu official (tùy chọn)

1. Đăng ký OAuth application trong phần Account Settings trên osu! và chọn Client Credentials.
2. Nhập Client ID, Client Secret và osu! User ID vào thanh **osu! official API** trong app.
3. Mở tab **Official** và bấm **Đồng bộ official** để lấy recent và best scores trực tiếp từ API.

Client secret được lưu bằng Windows Credential Manager, không lưu trong SQLite. Khi đồng bộ,
tab Official chỉ trao đổi dữ liệu online với API chính thức tại `osu.ppy.sh`; dữ liệu phân tích
object, lịch sử local và replay thô không được tải lên hoặc trộn vào chỉ số official.

Chạy trực tiếp `src-tauri/target/release/osu-hub.exe`; dữ liệu chỉ được đọc và phân tích trên máy.

## Chạy phát triển

```powershell
npm install
npm run tauri -- dev
```

Script `tauri` tự nạp môi trường MSVC x64 từ Visual Studio Build Tools, vì vậy có thể
chạy trực tiếp trong PowerShell thông thường.

## Build Windows

```powershell
npm run tauri -- build --no-bundle
```

File thực thi nằm trong `src-tauri/target/release/`.

## Phân tích bằng Codex qua MCP

Repository có MCP server local, chỉ đọc để Codex truy vấn dữ liệu Session Lens mà không nạp toàn bộ SQLite vào context. Xem hướng dẫn và danh sách tool tại [`mcp-server/README.md`](mcp-server/README.md).

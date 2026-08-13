# Agent Notes

## Project Boundaries

- This is one Windows Tauri 2 app, not a JavaScript monorepo: the Vite/vanilla TypeScript UI is under `src/`, the Rust crate is `src-tauri/`, and `mcp-server/` is a separate standard-library Python companion.
- `src/main.ts` owns UI rendering and calls commands registered in `src-tauri/src/lib.rs`. Rust response structs are mirrored manually in `src/types.ts`; keep both sides in sync.
- `src-tauri/src/store.rs` owns SQLite schema creation and inline column migrations. The MCP server queries that schema directly, so schema/report changes may also require updates to `mcp-server/server.py` and the synthetic schema/fixtures in `mcp-server/test_server.py`.
- End-user copy is Vietnamese while identifiers are English; preserve that split unless the task changes localization.

## Windows Setup And Commands

- Use npm 11 and the committed `package-lock.json`: `npm install`.
- Frontend typecheck plus production build: `npm run build`. There is no configured frontend test or lint command.
- Full desktop dev: `npm run tauri -- dev`. Unbundled release build: `npm run tauri -- build --no-bundle`.
- Always use `npm run tauri -- ...`, not `npx tauri`: `scripts/tauri-with-msvc.cmd` initializes the hardcoded VS 2022 Build Tools x64 environment.
- Plain `cargo test` fails in a normal PowerShell because MSVC include/library variables are absent. Run the Rust suite with `cmd.exe /d /s /c 'call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul && cargo test --manifest-path "src-tauri\Cargo.toml"'`.
- Focus one Rust test by adding its full name before `-- --exact`, for example `cargo test --manifest-path "src-tauri\Cargo.toml" analyzer::tests::od_five_windows_match_lazer -- --exact`, inside the same initialized `cmd.exe` command.
- Rust format check does not need MSVC setup: `cargo fmt --manifest-path "src-tauri/Cargo.toml" -- --check`.
- MCP suite: `python -m unittest "mcp-server/test_server.py" -v`. Focus one test with `-k`, for example `python -m unittest "mcp-server/test_server.py" -v -k test_tools_are_read_only_and_privacy_minimized`.

## Runtime And Data Constraints

- Desktop startup requires `%APPDATA%\osu\files` to exist; `SessionStore` recursively scans and watches it. The app database is `%APPDATA%\app.osuhub.sessionlens\session-lens.sqlite3`.
- Replays are all persisted, but local history/performance queries use the `ranked_replays` view and therefore include only beatmaps verified by official scores as `ranked` or `approved`. Preserve this filtering invariant.
- osu! API sync is optional and is the only online app path. Client ID/user ID are stored in SQLite; the client secret must remain in Windows Credential Manager.
- The MCP server must remain read-only and privacy-minimized: no arbitrary SQL, source paths, player identity, raw cursor frames, or raw API payloads. STDOUT is JSON-RPC only; diagnostics go to STDERR. Override its database with `OSU_HUB_DB_PATH`.
- Do not edit generated or installed trees: `node_modules/`, `dist/`, `src-tauri/target/`, `src-tauri/gen/`, `output/`, and `release/`.

## Pending Metric Improvements

Delete an item only after its implementation and focused verification are complete.

- Split timing into signed bias, mean absolute error, and unstable rate.
- Use radius-normalized aim error for comparisons across circle sizes.
- Weight aggregate metrics by analyzed object count or aggregate at object level instead of weighting every replay equally.
- Use median or trimmed means to reduce outlier sensitivity.
- Require stronger sample sizes and expose uncertainty for trend claims.
- Do not reuse one diagnostic input across multiple misses.
- Use the real osu!lazer ruleset when exact slider, stacking, and spinner parity is required.

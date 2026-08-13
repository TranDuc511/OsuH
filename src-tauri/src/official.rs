use crate::store::{OfficialScoreData, SessionStore};
use keyring::Entry;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

const CREDENTIAL_SERVICE: &str = "app.osuhub.sessionlens";
const CREDENTIAL_ACCOUNT: &str = "osu-api-client-secret";

#[derive(Clone, Debug, Serialize)]
pub struct OfficialStatus {
    pub configured: bool,
    pub user_id: Option<i64>,
    pub score_count: usize,
    pub last_sync_ms: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct OfficialSyncResult {
    pub fetched: usize,
    pub stored: usize,
    pub failed: usize,
    pub status: OfficialStatus,
}

pub fn configure(
    store: &SessionStore,
    client_id: i64,
    client_secret: &str,
    user_id: i64,
) -> Result<OfficialStatus, String> {
    if client_id <= 0 || user_id <= 0 || client_secret.trim().is_empty() {
        return Err("Client ID, client secret và osu! user ID phải hợp lệ".to_string());
    }
    credential_entry()?
        .set_password(client_secret.trim())
        .map_err(|error| format!("Không thể lưu secret vào Windows Credential Manager: {error}"))?;
    store
        .save_official_config(client_id, user_id)
        .map_err(|error| error.to_string())?;
    status(store)
}

pub fn status(store: &SessionStore) -> Result<OfficialStatus, String> {
    let config = store.official_config().map_err(|error| error.to_string())?;
    let has_secret = credential_entry()
        .and_then(|entry| entry.get_password().map_err(|error| error.to_string()))
        .is_ok();
    let score_count = store
        .official_score_count()
        .map_err(|error| error.to_string())?;
    let (last_sync_ms, last_error) = store
        .official_sync_meta()
        .map_err(|error| error.to_string())?;
    Ok(OfficialStatus {
        configured: config.is_some() && has_secret,
        user_id: config.map(|(_, user_id)| user_id),
        score_count,
        last_sync_ms,
        last_error,
    })
}

pub fn sync(store: &SessionStore, limit: usize) -> Result<OfficialSyncResult, String> {
    let (client_id, configured_user_id) = store
        .official_config()
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Chưa cấu hình osu! API".to_string())?;
    let client_secret = credential_entry()?
        .get_password()
        .map_err(|_| "Không tìm thấy client secret trong Windows Credential Manager".to_string())?;
    let token = request_token(client_id, &client_secret)?;
    let profile_pp = fetch_profile_pp(&token, configured_user_id)?;
    let per_type_limit = limit.clamp(1, 50);
    let mut scores = fetch_user_scores(&token, configured_user_id, "recent", per_type_limit, true)?;
    scores.extend(fetch_user_scores(
        &token,
        configured_user_id,
        "best",
        per_type_limit,
        false,
    )?);
    scores.retain(is_ranked_score);
    let mut seen = HashSet::new();
    scores.retain(|score| {
        score
            .get("id")
            .map(|id| seen.insert(id.to_string()))
            .unwrap_or(false)
    });
    let mut fetched = 0;
    let mut stored = 0;
    let mut failed = 0;

    for value in scores {
        match parse_score(value, configured_user_id).and_then(|score| {
            store
                .save_official_score(score)
                .map_err(|error| error.to_string())
        }) {
            Ok(linked_count) => {
                fetched += 1;
                stored += linked_count;
            }
            Err(_) => failed += 1,
        }
    }

    let sync_error = (failed > 0).then(|| format!("{failed} score không thể đồng bộ"));
    store
        .set_official_sync_result(sync_error.as_deref())
        .map_err(|error| error.to_string())?;
    store
        .save_official_profile_pp(profile_pp)
        .map_err(|error| error.to_string())?;
    Ok(OfficialSyncResult {
        fetched,
        stored,
        failed,
        status: status(store)?,
    })
}

fn is_ranked_score(value: &Value) -> bool {
    matches!(
        value
            .get("beatmap")
            .and_then(|beatmap| beatmap.get("status"))
            .and_then(Value::as_str),
        Some("ranked" | "approved")
    )
}

fn credential_entry() -> Result<Entry, String> {
    Entry::new(CREDENTIAL_SERVICE, CREDENTIAL_ACCOUNT)
        .map_err(|error| format!("Không thể mở Windows Credential Manager: {error}"))
}

fn request_token(client_id: i64, client_secret: &str) -> Result<String, String> {
    let response: Value = ureq::post("https://osu.ppy.sh/oauth/token")
        .set("Accept", "application/json")
        .send_form(&[
            ("client_id", &client_id.to_string()),
            ("client_secret", client_secret),
            ("grant_type", "client_credentials"),
            ("scope", "public"),
        ])
        .map_err(|error| format!("Không thể lấy osu! OAuth token: {error}"))?
        .into_json()
        .map_err(|error| format!("OAuth response không hợp lệ: {error}"))?;
    response
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "OAuth response không có access token".to_string())
}

fn fetch_user_scores(
    token: &str,
    user_id: i64,
    score_type: &str,
    limit: usize,
    include_fails: bool,
) -> Result<Vec<Value>, String> {
    let response: Value = ureq::get(&format!(
        "https://osu.ppy.sh/api/v2/users/{user_id}/scores/{score_type}"
    ))
    .query("mode", "osu")
    .query("legacy_only", "0")
    .query("include_fails", if include_fails { "1" } else { "0" })
    .query("limit", &limit.to_string())
    .set("Accept", "application/json")
    .set("Authorization", &format!("Bearer {token}"))
    .call()
    .map_err(|error| format!("Không thể lấy {score_type} scores: {error}"))?
    .into_json()
    .map_err(|error| format!("{score_type} scores trả về JSON lỗi: {error}"))?;
    response
        .as_array()
        .cloned()
        .ok_or_else(|| format!("{score_type} scores không phải danh sách"))
}

fn fetch_profile_pp(token: &str, user_id: i64) -> Result<f64, String> {
    let response: Value = ureq::get(&format!("https://osu.ppy.sh/api/v2/users/{user_id}/osu"))
        .set("Accept", "application/json")
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|error| format!("Không thể lấy hồ sơ osu!: {error}"))?
        .into_json()
        .map_err(|error| format!("Hồ sơ osu! trả về JSON lỗi: {error}"))?;
    parse_profile_pp(&response)
}

fn parse_profile_pp(profile: &Value) -> Result<f64, String> {
    profile
        .get("statistics")
        .and_then(|statistics| statistics.get("pp"))
        .and_then(Value::as_f64)
        .ok_or_else(|| "Hồ sơ osu! không có PP".to_string())
}

fn parse_score(value: Value, configured_user_id: i64) -> Result<OfficialScoreData, String> {
    let score_id = value
        .get("id")
        .and_then(|value| {
            value
                .as_u64()
                .map(|id| id.to_string())
                .or_else(|| value.as_str().map(str::to_string))
        })
        .ok_or_else(|| "Official score thiếu ID".to_string())?;
    let user_id = value
        .get("user_id")
        .and_then(Value::as_i64)
        .unwrap_or(configured_user_id);
    if user_id != configured_user_id {
        return Err(format!(
            "Score {score_id} không thuộc user {configured_user_id}"
        ));
    }
    let beatmap = value.get("beatmap");
    let statistics = value.get("statistics");
    let mods_json = serde_json::to_string(value.get("mods").unwrap_or(&Value::Null))
        .map_err(|error| error.to_string())?;
    let raw_json = serde_json::to_string(&value).map_err(|error| error.to_string())?;
    Ok(OfficialScoreData {
        score_id,
        user_id,
        beatmap_hash: beatmap
            .and_then(|beatmap| beatmap.get("checksum"))
            .and_then(Value::as_str)
            .map(str::to_string),
        pp: value.get("pp").and_then(Value::as_f64),
        accuracy: value.get("accuracy").and_then(Value::as_f64),
        max_combo: value.get("max_combo").and_then(Value::as_i64),
        miss: statistics
            .and_then(|statistics| {
                statistics
                    .get("miss")
                    .or_else(|| statistics.get("count_miss"))
            })
            .and_then(Value::as_i64),
        star_rating: beatmap
            .and_then(|beatmap| beatmap.get("difficulty_rating"))
            .and_then(Value::as_f64),
        ranked_status: beatmap
            .and_then(|beatmap| beatmap.get("status"))
            .and_then(Value::as_str)
            .map(str::to_string),
        played_at: value
            .get("ended_at")
            .or_else(|| value.get("created_at"))
            .and_then(Value::as_str)
            .map(str::to_string),
        mods_json,
        raw_json,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_current_official_score_shape() {
        let value = serde_json::json!({
            "id": 123456789,
            "user_id": 16747408,
            "accuracy": 0.9876,
            "pp": 214.5,
            "max_combo": 777,
            "statistics": { "miss": 2 },
            "mods": [{ "acronym": "HD" }],
            "ended_at": "2026-08-10T12:00:00Z",
            "beatmap": { "checksum": "abc", "difficulty_rating": 5.42, "status": "ranked" }
        });
        let score = parse_score(value, 16747408).unwrap();
        assert_eq!(score.score_id, "123456789");
        assert_eq!(score.pp, Some(214.5));
        assert_eq!(score.miss, Some(2));
        assert_eq!(score.star_rating, Some(5.42));
    }

    #[test]
    fn only_ranked_and_approved_scores_are_counted() {
        for status in ["ranked", "approved"] {
            let value = serde_json::json!({ "beatmap": { "status": status } });
            assert!(is_ranked_score(&value));
        }

        for status in ["graveyard", "wip", "pending", "qualified", "loved"] {
            let value = serde_json::json!({ "beatmap": { "status": status } });
            assert!(!is_ranked_score(&value));
        }
        assert!(!is_ranked_score(&serde_json::json!({})));
    }

    #[test]
    fn reads_profile_pp_from_official_user_statistics() {
        let profile = serde_json::json!({ "statistics": { "pp": 4123.45 } });

        assert_eq!(parse_profile_pp(&profile).unwrap(), 4123.45);
    }
}

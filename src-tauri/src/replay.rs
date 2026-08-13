use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::{BufReader, Cursor, Read},
};
use thiserror::Error;

const LEFT_1: i32 = 1;
const RIGHT_1: i32 = 2;
const LEFT_2: i32 = 4;
const RIGHT_2: i32 = 8;

#[derive(Debug, Error)]
pub enum ReplayError {
    #[error("Không thể đọc replay: {0}")]
    Io(#[from] std::io::Error),
    #[error("Replay không hợp lệ: {0}")]
    Invalid(String),
    #[error("Không thể giải nén dữ liệu replay: {0}")]
    Decompress(String),
}

#[derive(Clone, Debug)]
pub struct ReplayFrame {
    pub time: f64,
    pub x: f64,
    pub y: f64,
    pub keys: i32,
}

#[derive(Clone, Debug)]
pub struct PressEvent {
    pub time: f64,
    pub x: f64,
    pub y: f64,
    pub key: &'static str,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ReplayInfo {
    pub player_name: String,
    pub beatmap_hash: String,
    pub replay_hash: String,
    pub game_version: i32,
    pub mods: i32,
    pub mod_names: Vec<String>,
    pub frame_count: usize,
    pub press_count: usize,
    pub count_300: u16,
    pub count_100: u16,
    pub count_50: u16,
    pub count_geki: u16,
    pub count_katu: u16,
    pub count_miss: u16,
    pub total_score: i32,
    pub max_combo: u16,
    pub perfect: bool,
    pub played_at_ms: i64,
    pub legacy_online_id: i64,
    pub online_id: i64,
    pub client_version: String,
    pub rank: Option<String>,
    pub user_id: i32,
    pub total_score_without_mods: Option<i64>,
    pub mods_json: Value,
    pub statistics_json: Value,
    pub maximum_statistics_json: Value,
    pub pauses: Vec<i32>,
}

impl ReplayInfo {
    pub fn header_accuracy(&self) -> f64 {
        let total = self.count_300 as u64
            + self.count_100 as u64
            + self.count_50 as u64
            + self.count_miss as u64;
        if total == 0 {
            0.0
        } else {
            (self.count_300 as u64 * 300 + self.count_100 as u64 * 100 + self.count_50 as u64 * 50)
                as f64
                / (total * 300) as f64
                * 100.0
        }
    }
}

#[derive(Default, Deserialize)]
struct LazerScoreExtra {
    #[serde(default)]
    online_id: i64,
    #[serde(default)]
    mods: Value,
    #[serde(default)]
    statistics: Value,
    #[serde(default)]
    maximum_statistics: Value,
    #[serde(default)]
    client_version: String,
    #[serde(default)]
    rank: Option<String>,
    #[serde(default = "default_negative_one")]
    user_id: i32,
    total_score_without_mods: Option<i64>,
    #[serde(default)]
    pauses: Vec<i32>,
}

fn default_negative_one() -> i32 {
    -1
}

#[derive(Clone, Debug)]
pub struct ParsedReplay {
    pub info: ReplayInfo,
    pub frames: Vec<ReplayFrame>,
    pub presses: Vec<PressEvent>,
}

struct Reader<'a> {
    cursor: Cursor<&'a [u8]>,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            cursor: Cursor::new(bytes),
        }
    }

    fn read_exact<const N: usize>(&mut self) -> Result<[u8; N], ReplayError> {
        let mut data = [0_u8; N];
        self.cursor.read_exact(&mut data)?;
        Ok(data)
    }

    fn u8(&mut self) -> Result<u8, ReplayError> {
        Ok(self.read_exact::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16, ReplayError> {
        Ok(u16::from_le_bytes(self.read_exact()?))
    }
    fn i32(&mut self) -> Result<i32, ReplayError> {
        Ok(i32::from_le_bytes(self.read_exact()?))
    }
    fn i64(&mut self) -> Result<i64, ReplayError> {
        Ok(i64::from_le_bytes(self.read_exact()?))
    }

    fn osu_string(&mut self) -> Result<String, ReplayError> {
        match self.u8()? {
            0x00 => Ok(String::new()),
            0x0b => {
                let length = self.uleb128()?;
                let mut data = vec![0; length];
                self.cursor.read_exact(&mut data)?;
                String::from_utf8(data)
                    .map_err(|_| ReplayError::Invalid("chuỗi UTF-8 bị lỗi".into()))
            }
            marker => Err(ReplayError::Invalid(format!(
                "marker chuỗi không hỗ trợ: {marker:#x}"
            ))),
        }
    }

    fn uleb128(&mut self) -> Result<usize, ReplayError> {
        let mut value = 0_usize;
        let mut shift = 0;
        loop {
            let byte = self.u8()?;
            value |= ((byte & 0x7f) as usize) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            shift += 7;
            if shift > 28 {
                return Err(ReplayError::Invalid("ULEB128 quá dài".into()));
            }
        }
    }

    fn bytes(&mut self, length: usize) -> Result<Vec<u8>, ReplayError> {
        let mut data = vec![0; length];
        self.cursor.read_exact(&mut data)?;
        Ok(data)
    }

    fn remaining(&self) -> usize {
        self.cursor
            .get_ref()
            .len()
            .saturating_sub(self.cursor.position() as usize)
    }
}

pub fn parse_replay(path: &str) -> Result<ParsedReplay, ReplayError> {
    let bytes = fs::read(path)?;
    let mut reader = Reader::new(&bytes);
    let mode = reader.u8()?;
    if mode != 0 {
        return Err(ReplayError::Invalid("MVP chỉ hỗ trợ osu!standard".into()));
    }

    let game_version = reader.i32()?;
    let beatmap_hash = reader.osu_string()?;
    let player_name = reader.osu_string()?;
    let replay_hash = reader.osu_string()?;
    let count_300 = reader.u16()?;
    let count_100 = reader.u16()?;
    let count_50 = reader.u16()?;
    let count_geki = reader.u16()?;
    let count_katu = reader.u16()?;
    let count_miss = reader.u16()?;
    let total_score = reader.i32()?;
    let max_combo = reader.u16()?;
    let perfect = reader.u8()? != 0;
    let mods = reader.i32()?;
    let _life_bar = reader.osu_string()?;
    let timestamp_ticks = reader.i64()?;
    let compressed_length = reader.i32()?;
    if compressed_length <= 0 || compressed_length as usize > bytes.len() {
        return Err(ReplayError::Invalid(
            "kích thước replay frame không hợp lệ".into(),
        ));
    }

    let compressed = reader.bytes(compressed_length as usize)?;
    let mut decompressed = Vec::new();
    lzma_rs::lzma_decompress(
        &mut BufReader::new(Cursor::new(compressed)),
        &mut decompressed,
    )
    .map_err(|error| ReplayError::Decompress(error.to_string()))?;
    let replay_text = String::from_utf8(decompressed)
        .map_err(|_| ReplayError::Invalid("dữ liệu frame không phải UTF-8".into()))?;
    let frames = parse_frames(&replay_text)?;
    let presses = extract_presses(&frames);
    let legacy_online_id = if reader.remaining() >= 8 {
        reader.i64()?
    } else {
        -1
    };
    let extra = read_lazer_score_extra(&mut reader)?;
    let mut names = mod_names(mods);
    append_lazer_mod_names(&mut names, &extra.mods);

    Ok(ParsedReplay {
        info: ReplayInfo {
            player_name,
            beatmap_hash,
            replay_hash,
            game_version,
            mods,
            mod_names: names,
            frame_count: frames.len(),
            press_count: presses.len(),
            count_300,
            count_100,
            count_50,
            count_geki,
            count_katu,
            count_miss,
            total_score,
            max_combo,
            perfect,
            played_at_ms: ticks_to_unix_ms(timestamp_ticks),
            legacy_online_id,
            online_id: extra.online_id,
            client_version: extra.client_version,
            rank: extra.rank,
            user_id: extra.user_id,
            total_score_without_mods: extra.total_score_without_mods,
            mods_json: extra.mods,
            statistics_json: extra.statistics,
            maximum_statistics_json: extra.maximum_statistics,
            pauses: extra.pauses,
        },
        frames,
        presses,
    })
}

fn ticks_to_unix_ms(ticks: i64) -> i64 {
    const UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
    ticks.saturating_sub(UNIX_EPOCH_TICKS) / 10_000
}

fn read_lazer_score_extra(reader: &mut Reader<'_>) -> Result<LazerScoreExtra, ReplayError> {
    if reader.remaining() < 4 {
        return Ok(LazerScoreExtra::default());
    }
    let length = reader.i32()?;
    if length <= 0 || length as usize > reader.remaining() {
        return Ok(LazerScoreExtra::default());
    }
    let compressed = reader.bytes(length as usize)?;
    let mut decompressed = Vec::new();
    lzma_rs::lzma_decompress(
        &mut BufReader::new(Cursor::new(compressed)),
        &mut decompressed,
    )
    .map_err(|error| ReplayError::Decompress(error.to_string()))?;
    serde_json::from_slice(&decompressed)
        .map_err(|error| ReplayError::Invalid(format!("metadata lazer bị lỗi: {error}")))
}

fn append_lazer_mod_names(names: &mut Vec<String>, mods: &Value) {
    let Some(items) = mods.as_array() else { return };
    for acronym in items
        .iter()
        .filter_map(|item| item.get("acronym").and_then(Value::as_str))
    {
        if !names.iter().any(|name| name == acronym) {
            names.push(acronym.to_string());
        }
    }
}

fn parse_frames(text: &str) -> Result<Vec<ReplayFrame>, ReplayError> {
    let mut frames = Vec::new();
    let mut time = 0_f64;
    for entry in text.split(',').filter(|entry| !entry.trim().is_empty()) {
        let mut fields = entry.split('|');
        let delta = fields
            .next()
            .and_then(|v| v.parse::<f64>().ok())
            .ok_or_else(|| ReplayError::Invalid("delta time frame bị lỗi".into()))?;
        let x = fields
            .next()
            .and_then(|v| v.parse::<f64>().ok())
            .ok_or_else(|| ReplayError::Invalid("tọa độ X frame bị lỗi".into()))?;
        let y = fields
            .next()
            .and_then(|v| v.parse::<f64>().ok())
            .ok_or_else(|| ReplayError::Invalid("tọa độ Y frame bị lỗi".into()))?;
        let keys = fields
            .next()
            .and_then(|v| v.parse::<i32>().ok())
            .ok_or_else(|| ReplayError::Invalid("trạng thái phím frame bị lỗi".into()))?;
        if delta == -12345.0 {
            continue;
        }
        time += delta;
        if time.is_finite() && x.is_finite() && y.is_finite() {
            frames.push(ReplayFrame { time, x, y, keys });
        }
    }
    if frames.is_empty() {
        return Err(ReplayError::Invalid("replay không có frame".into()));
    }
    Ok(frames)
}

fn extract_presses(frames: &[ReplayFrame]) -> Vec<PressEvent> {
    let mut presses = Vec::new();
    let mut previous_left = false;
    let mut previous_right = false;
    for frame in frames {
        let left = frame.keys & (LEFT_1 | LEFT_2) != 0;
        let right = frame.keys & (RIGHT_1 | RIGHT_2) != 0;
        if left && !previous_left {
            presses.push(PressEvent {
                time: frame.time,
                x: frame.x,
                y: frame.y,
                key: "Left",
            });
        }
        if right && !previous_right {
            presses.push(PressEvent {
                time: frame.time,
                x: frame.x,
                y: frame.y,
                key: "Right",
            });
        }
        previous_left = left;
        previous_right = right;
    }
    presses
}

fn mod_names(mods: i32) -> Vec<String> {
    let mut names = Vec::new();
    for (flag, name) in [
        (1, "NF"),
        (2, "EZ"),
        (8, "HD"),
        (16, "HR"),
        (32, "SD"),
        (64, "DT"),
        (256, "HT"),
        (512, "NC"),
        (1024, "FL"),
        (16384, "PF"),
    ] {
        if mods & flag != 0 {
            names.push(name.to_string());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_osu_string(output: &mut Vec<u8>, value: &str) {
        if value.is_empty() {
            output.push(0);
            return;
        }
        assert!(value.len() < 128);
        output.extend([0x0b, value.len() as u8]);
        output.extend(value.as_bytes());
    }

    #[test]
    fn extracts_press_edges_without_repeats() {
        let frames = vec![
            ReplayFrame {
                time: 0.0,
                x: 0.0,
                y: 0.0,
                keys: 0,
            },
            ReplayFrame {
                time: 10.0,
                x: 1.0,
                y: 1.0,
                keys: LEFT_1,
            },
            ReplayFrame {
                time: 20.0,
                x: 2.0,
                y: 2.0,
                keys: LEFT_1,
            },
            ReplayFrame {
                time: 30.0,
                x: 3.0,
                y: 3.0,
                keys: 0,
            },
            ReplayFrame {
                time: 40.0,
                x: 4.0,
                y: 4.0,
                keys: RIGHT_2,
            },
        ];
        let presses = extract_presses(&frames);
        assert_eq!(presses.len(), 2);
        assert_eq!(presses[0].time, 10.0);
        assert_eq!(presses[1].key, "Right");
    }

    #[test]
    fn parses_a_complete_legacy_replay_container() {
        let replay_text = b"0|256|192|0,1000|260|190|1,16|262|191|0,-12345|0|0|0,";
        let mut compressed = Vec::new();
        lzma_rs::lzma_compress(&mut Cursor::new(replay_text), &mut compressed).unwrap();

        let mut bytes = vec![0];
        bytes.extend(20260810_i32.to_le_bytes());
        push_osu_string(&mut bytes, "0123456789abcdef0123456789abcdef");
        push_osu_string(&mut bytes, "test-player");
        push_osu_string(&mut bytes, "replay-hash");
        for _ in 0..6 {
            bytes.extend(0_u16.to_le_bytes());
        }
        bytes.extend(300_i32.to_le_bytes());
        bytes.extend(1_u16.to_le_bytes());
        bytes.push(1);
        bytes.extend(0_i32.to_le_bytes());
        push_osu_string(&mut bytes, "");
        bytes.extend(0_i64.to_le_bytes());
        bytes.extend((compressed.len() as i32).to_le_bytes());
        bytes.extend(compressed);

        let path =
            std::env::temp_dir().join(format!("osu_hub_replay_test_{}.osr", std::process::id()));
        fs::write(&path, bytes).unwrap();
        let parsed = parse_replay(path.to_str().unwrap()).unwrap();
        fs::remove_file(path).unwrap();

        assert_eq!(parsed.info.player_name, "test-player");
        assert_eq!(parsed.info.frame_count, 3);
        assert_eq!(parsed.info.press_count, 1);
        assert_eq!(parsed.presses[0].time, 1000.0);
        assert_eq!(parsed.presses[0].x, 260.0);
    }
}

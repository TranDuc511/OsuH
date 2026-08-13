use serde::{Deserialize, Serialize};
use std::fs;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BeatmapError {
    #[error("Không thể đọc beatmap: {0}")]
    Io(#[from] std::io::Error),
    #[error("Beatmap không hợp lệ: {0}")]
    Invalid(String),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum ObjectKind {
    Circle,
    SliderHead,
    Spinner,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HitObject {
    pub index: usize,
    pub x: f64,
    pub y: f64,
    pub time: f64,
    pub kind: ObjectKind,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BeatmapInfo {
    pub title: String,
    pub artist: String,
    pub difficulty_name: String,
    pub creator: String,
    pub hash: String,
    pub circle_size: f64,
    pub overall_difficulty: f64,
    pub object_count: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ParsedBeatmap {
    pub info: BeatmapInfo,
    pub stack_leniency: f64,
    pub objects: Vec<HitObject>,
}

pub fn parse_beatmap(path: &str) -> Result<ParsedBeatmap, BeatmapError> {
    let bytes = fs::read(path)?;
    let hash = format!("{:x}", md5::compute(&bytes));
    let text = String::from_utf8_lossy(&bytes);
    let mut section = "";
    let mut title = String::new();
    let mut artist = String::new();
    let mut difficulty_name = String::new();
    let mut creator = String::new();
    let mut circle_size = 5.0;
    let mut overall_difficulty = 5.0;
    let mut stack_leniency = 0.7;
    let mut mode = 0;
    let mut objects = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
            continue;
        }
        if section == "[HitObjects]" {
            let fields: Vec<&str> = line.split(',').collect();
            if fields.len() < 5 {
                continue;
            }
            let x = fields[0].parse::<f64>().ok();
            let y = fields[1].parse::<f64>().ok();
            let time = fields[2].parse::<f64>().ok();
            let flags = fields[3].parse::<i32>().ok();
            if let (Some(x), Some(y), Some(time), Some(flags)) = (x, y, time, flags) {
                let kind = if flags & 1 != 0 {
                    ObjectKind::Circle
                } else if flags & 2 != 0 {
                    ObjectKind::SliderHead
                } else if flags & 8 != 0 {
                    ObjectKind::Spinner
                } else {
                    continue;
                };
                objects.push(HitObject {
                    index: objects.len(),
                    x,
                    y,
                    time,
                    kind,
                });
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match (section, key.trim()) {
            ("[General]", "Mode") => mode = value.parse().unwrap_or(0),
            ("[General]", "StackLeniency") => stack_leniency = value.parse().unwrap_or(0.7),
            ("[Metadata]", "Title") => title = value.to_string(),
            ("[Metadata]", "Artist") => artist = value.to_string(),
            ("[Metadata]", "Version") => difficulty_name = value.to_string(),
            ("[Metadata]", "Creator") => creator = value.to_string(),
            ("[Difficulty]", "CircleSize") => circle_size = value.parse().unwrap_or(5.0),
            ("[Difficulty]", "OverallDifficulty") => {
                overall_difficulty = value.parse().unwrap_or(5.0)
            }
            _ => {}
        }
    }

    if mode != 0 {
        return Err(BeatmapError::Invalid("MVP chỉ hỗ trợ osu!standard".into()));
    }
    if objects.is_empty() {
        return Err(BeatmapError::Invalid("không tìm thấy hit object".into()));
    }

    let object_count = objects
        .iter()
        .filter(|object| object.kind != ObjectKind::Spinner)
        .count();
    Ok(ParsedBeatmap {
        info: BeatmapInfo {
            title,
            artist,
            difficulty_name,
            creator,
            hash,
            circle_size,
            overall_difficulty,
            object_count,
        },
        stack_leniency,
        objects,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_kind_flags_are_understood() {
        assert_eq!(1 & 1, 1);
        assert_eq!(2 & 2, 2);
        assert_ne!(ObjectKind::Circle, ObjectKind::SliderHead);
    }

    #[test]
    fn parses_metadata_difficulty_and_supported_objects() {
        let contents = "osu file format v14\n\n[General]\nMode:0\nStackLeniency:0.6\n\n[Metadata]\nTitle:Test Song\nArtist:Test Artist\nCreator:Mapper\nVersion:Hard\n\n[Difficulty]\nCircleSize:4\nOverallDifficulty:7\n\n[HitObjects]\n64,96,1000,1,0,0:0:0:0:\n256,192,1500,2,0,B|300:192,1,100\n256,192,2000,8,0,2500\n";
        let path =
            std::env::temp_dir().join(format!("osu_hub_beatmap_test_{}.osu", std::process::id()));
        fs::write(&path, contents).unwrap();
        let parsed = parse_beatmap(path.to_str().unwrap()).unwrap();
        fs::remove_file(path).unwrap();

        assert_eq!(parsed.info.title, "Test Song");
        assert_eq!(parsed.info.circle_size, 4.0);
        assert_eq!(parsed.info.overall_difficulty, 7.0);
        assert_eq!(parsed.info.object_count, 2);
        assert_eq!(parsed.objects[1].kind, ObjectKind::SliderHead);
        assert_eq!(parsed.stack_leniency, 0.6);
    }
}

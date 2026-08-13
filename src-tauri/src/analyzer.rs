use crate::{
    beatmap::{ObjectKind, ParsedBeatmap},
    replay::{ParsedReplay, PressEvent},
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

const MOD_EASY: i32 = 2;
const MOD_HARD_ROCK: i32 = 16;
const MOD_DOUBLE_TIME: i32 = 64;
const MOD_HALF_TIME: i32 = 256;
const MOD_NIGHTCORE: i32 = 512;
const SUPPORTED_MODS: i32 = 1 | 2 | 8 | 16 | 32 | 64 | 256 | 512 | 1024 | 16384;

#[derive(Debug, Error)]
pub enum AnalysisError {
    #[error("Replay và beatmap không cùng hash. Hãy chọn đúng phiên bản beatmap.")]
    HashMismatch,
    #[error("Không có object có thể phân tích")]
    NoObjects,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ObjectAnalysis {
    pub index: usize,
    pub object_type: String,
    pub target_time: f64,
    pub target_x: f64,
    pub target_y: f64,
    pub radius: f64,
    pub input_time: Option<f64>,
    pub input_x: Option<f64>,
    pub input_y: Option<f64>,
    pub key: Option<String>,
    pub timing_error_ms: Option<f64>,
    pub realtime_timing_error_ms: Option<f64>,
    pub distance_error: Option<f64>,
    pub normalized_distance: Option<f64>,
    pub longitudinal_error: Option<f64>,
    pub lateral_error: Option<f64>,
    pub judgement: String,
    pub diagnosis: String,
    pub confidence: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AnalysisSummary {
    pub accuracy: f64,
    pub great: usize,
    pub ok: usize,
    pub meh: usize,
    pub miss: usize,
    pub average_timing_error_ms: Option<f64>,
    pub median_timing_error_ms: Option<f64>,
    pub unstable_rate: Option<f64>,
    pub average_aim_error: Option<f64>,
    pub late_ratio: Option<f64>,
    pub analyzed_objects: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AnalysisReport {
    pub replay: crate::replay::ReplayInfo,
    pub beatmap: crate::beatmap::BeatmapInfo,
    pub summary: AnalysisSummary,
    pub objects: Vec<ObjectAnalysis>,
    pub warnings: Vec<String>,
    pub clock_rate: f64,
}

pub fn analyze(
    replay: ParsedReplay,
    mut beatmap: ParsedBeatmap,
) -> Result<AnalysisReport, AnalysisError> {
    if !replay.info.beatmap_hash.is_empty()
        && replay.info.beatmap_hash.to_lowercase() != beatmap.info.hash
    {
        return Err(AnalysisError::HashMismatch);
    }

    let mods = replay.info.mods;
    let clock_rate = if mods & (MOD_DOUBLE_TIME | MOD_NIGHTCORE) != 0 {
        1.5
    } else if mods & MOD_HALF_TIME != 0 {
        0.75
    } else {
        1.0
    };

    let mut circle_size = beatmap.info.circle_size;
    let mut overall_difficulty = beatmap.info.overall_difficulty;
    if mods & MOD_EASY != 0 {
        circle_size *= 0.5;
        overall_difficulty *= 0.5;
    }
    if mods & MOD_HARD_ROCK != 0 {
        circle_size = (circle_size * 1.3).min(10.0);
        overall_difficulty = (overall_difficulty * 1.4).min(10.0);
        for object in &mut beatmap.objects {
            object.y = 384.0 - object.y;
        }
    }

    let radius = circle_radius(circle_size);
    let windows = hit_windows(overall_difficulty);
    let mut matcher = TemporalPressMatcher::new(&replay.presses);
    let objects_to_analyze: Vec<_> = beatmap
        .objects
        .iter()
        .filter(|object| object.kind != ObjectKind::Spinner)
        .collect();
    if objects_to_analyze.is_empty() {
        return Err(AnalysisError::NoObjects);
    }

    let mut output = Vec::with_capacity(objects_to_analyze.len());
    let mut previous_target: Option<(f64, f64)> = None;

    for object in objects_to_analyze {
        let (matched_index, diagnostic_index) = matcher.match_object(
            object.time,
            object.x,
            object.y,
            radius,
            windows.meh,
            windows.miss,
        );
        let event = diagnostic_index.map(|index| &replay.presses[index]);

        let timing = event.map(|event| event.time - object.time);
        let distance = event.map(|event| distance(event.x, event.y, object.x, object.y));
        let successful = matched_index.is_some();
        let judgement = if successful {
            result_for(timing.unwrap_or_default().abs(), windows)
        } else {
            "Miss"
        };
        let (longitudinal, lateral) = match (event, previous_target) {
            (Some(event), Some(previous)) => {
                directional_error(previous, (object.x, object.y), (event.x, event.y))
            }
            _ => (None, None),
        };
        let (diagnosis, confidence) = diagnose(successful, timing, distance, radius, longitudinal);

        output.push(ObjectAnalysis {
            index: object.index,
            object_type: match object.kind {
                ObjectKind::Circle => "Circle",
                ObjectKind::SliderHead => "Slider head",
                ObjectKind::Spinner => "Spinner",
            }
            .to_string(),
            target_time: object.time,
            target_x: object.x,
            target_y: object.y,
            radius,
            input_time: event.map(|event| event.time),
            input_x: event.map(|event| event.x),
            input_y: event.map(|event| event.y),
            key: event.map(|event| event.key.to_string()),
            timing_error_ms: timing,
            realtime_timing_error_ms: timing.map(|value| value / clock_rate),
            distance_error: distance,
            normalized_distance: distance.map(|value| value / radius),
            longitudinal_error: longitudinal,
            lateral_error: lateral,
            judgement: judgement.to_string(),
            diagnosis: diagnosis.to_string(),
            confidence,
        });
        previous_target = Some((object.x, object.y));
    }

    let summary = summarize(&output, clock_rate);
    let mut warnings = vec![
        "MVP v0.1 phân tích circle và slider head; slider tracking, tick, repeat và spinner chưa được chấm lại.".to_string(),
        format!("Stacking chưa được áp dụng (StackLeniency {:.2}); các object xếp chồng có thể lệch vài osu!px.", beatmap.stack_leniency),
    ];
    if mods & !SUPPORTED_MODS != 0 {
        warnings.push(
            "Replay có mod ngoài tập legacy được MVP hỗ trợ; vị trí hoặc timing có thể khác lazer."
                .to_string(),
        );
    }
    if !replay.frames.is_empty() {
        warnings.push("Kết quả là bộ ghép nhẹ theo input edges; chưa chạy toàn bộ DrawableRuleset headless của lazer.".to_string());
    }

    Ok(AnalysisReport {
        replay: replay.info,
        beatmap: beatmap.info,
        summary,
        objects: output,
        warnings,
        clock_rate,
    })
}

#[derive(Clone, Copy)]
struct Windows {
    great: f64,
    ok: f64,
    meh: f64,
    miss: f64,
}

fn difficulty_range(difficulty: f64, min: f64, mid: f64, max: f64) -> f64 {
    if difficulty > 5.0 {
        mid + (max - mid) * (difficulty - 5.0) / 5.0
    } else if difficulty < 5.0 {
        mid - (mid - min) * (5.0 - difficulty) / 5.0
    } else {
        mid
    }
}

fn hit_windows(od: f64) -> Windows {
    Windows {
        great: difficulty_range(od, 80.0, 50.0, 20.0).floor() - 0.5,
        ok: difficulty_range(od, 140.0, 100.0, 60.0).floor() - 0.5,
        meh: difficulty_range(od, 200.0, 150.0, 100.0).floor() - 0.5,
        miss: 400.0,
    }
}

fn circle_radius(cs: f64) -> f64 {
    let normalized = (cs - 5.0) / 5.0;
    64.0 * ((1.0 - 0.7 * normalized) / 2.0) * 1.00041
}

/// Matches time-sorted hit objects against time-sorted replay presses.
///
/// `left` only moves forward. Therefore presses older than the diagnostic
/// window are never inspected again. Work is O(objects + presses + candidates
/// inside overlapping windows), rather than scanning every press per object.
struct TemporalPressMatcher<'a> {
    presses: &'a [PressEvent],
    used: Vec<bool>,
    left: usize,
    inspected_candidates: usize,
}

impl<'a> TemporalPressMatcher<'a> {
    fn new(presses: &'a [PressEvent]) -> Self {
        debug_assert!(presses.windows(2).all(|pair| pair[0].time <= pair[1].time));
        Self {
            presses,
            used: vec![false; presses.len()],
            left: 0,
            inspected_candidates: 0,
        }
    }

    fn match_object(
        &mut self,
        time: f64,
        x: f64,
        y: f64,
        radius: f64,
        scoring_window: f64,
        diagnostic_window: f64,
    ) -> (Option<usize>, Option<usize>) {
        let window_start = time - diagnostic_window;
        while self.left < self.presses.len() && self.presses[self.left].time < window_start {
            self.left += 1;
        }

        let window_end = time + diagnostic_window;
        let mut scoring_match: Option<(usize, f64)> = None;
        let mut diagnostic_match: Option<(usize, f64)> = None;
        let mut index = self.left;

        while index < self.presses.len() && self.presses[index].time <= window_end {
            self.inspected_candidates += 1;
            if !self.used[index] {
                let event = &self.presses[index];
                let timing_distance = (event.time - time).abs();

                if diagnostic_match.is_none_or(|(_, best_distance)| timing_distance < best_distance)
                {
                    diagnostic_match = Some((index, timing_distance));
                }

                if timing_distance <= scoring_window
                    && distance(event.x, event.y, x, y) <= radius
                    && scoring_match
                        .is_none_or(|(_, best_distance)| timing_distance < best_distance)
                {
                    scoring_match = Some((index, timing_distance));
                }
            }
            index += 1;
        }

        if let Some((matched_index, _)) = scoring_match {
            self.used[matched_index] = true;
            (Some(matched_index), Some(matched_index))
        } else {
            (None, diagnostic_match.map(|(index, _)| index))
        }
    }
}

fn result_for(offset: f64, windows: Windows) -> &'static str {
    if offset <= windows.great {
        "Great"
    } else if offset <= windows.ok {
        "Ok"
    } else if offset <= windows.meh {
        "Meh"
    } else {
        "Miss"
    }
}

fn distance(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt()
}

fn directional_error(
    previous: (f64, f64),
    target: (f64, f64),
    input: (f64, f64),
) -> (Option<f64>, Option<f64>) {
    let dx = target.0 - previous.0;
    let dy = target.1 - previous.1;
    let length = (dx * dx + dy * dy).sqrt();
    if length < 0.001 {
        return (None, None);
    }
    let ux = dx / length;
    let uy = dy / length;
    let ex = input.0 - target.0;
    let ey = input.1 - target.1;
    (Some(ex * ux + ey * uy), Some(ux * ey - uy * ex))
}

fn diagnose(
    successful: bool,
    timing: Option<f64>,
    distance_error: Option<f64>,
    radius: f64,
    longitudinal: Option<f64>,
) -> (&'static str, f64) {
    match (successful, timing, distance_error) {
        (false, None, _) => ("Không có input gần object", 0.74),
        (false, Some(offset), Some(_distance)) if offset.abs() > 200.0 => (
            if offset > 0.0 {
                "Bấm quá muộn"
            } else {
                "Bấm quá sớm"
            },
            0.82,
        ),
        (false, _, Some(distance)) if distance > radius => {
            if longitudinal.unwrap_or(0.0) > radius * 0.25 {
                ("Overaim", 0.76)
            } else if longitudinal.unwrap_or(0.0) < -radius * 0.25 {
                ("Underaim", 0.76)
            } else {
                ("Aim miss", 0.78)
            }
        }
        (true, Some(offset), _) if offset > 20.0 => ("Hơi muộn", 0.68),
        (true, Some(offset), _) if offset < -20.0 => ("Hơi sớm", 0.68),
        (true, _, Some(distance)) if distance > radius * 0.72 => ("Edge hit", 0.72),
        (true, _, _) => ("Ổn định", 0.64),
        _ => ("Chưa đủ dữ liệu", 0.35),
    }
}

fn summarize(objects: &[ObjectAnalysis], clock_rate: f64) -> AnalysisSummary {
    let great = objects
        .iter()
        .filter(|object| object.judgement == "Great")
        .count();
    let ok = objects
        .iter()
        .filter(|object| object.judgement == "Ok")
        .count();
    let meh = objects
        .iter()
        .filter(|object| object.judgement == "Meh")
        .count();
    let miss = objects
        .iter()
        .filter(|object| object.judgement == "Miss")
        .count();
    let total = objects.len();
    let accuracy = if total == 0 {
        0.0
    } else {
        (great * 300 + ok * 100 + meh * 50) as f64 / (total * 300) as f64 * 100.0
    };
    let timing: Vec<f64> = objects
        .iter()
        .filter(|object| object.judgement != "Miss")
        .filter_map(|object| object.timing_error_ms)
        .collect();
    let aim: Vec<f64> = objects
        .iter()
        .filter_map(|object| object.distance_error)
        .collect();
    let average_timing_error_ms = mean(&timing);
    let median_timing_error_ms = median(&timing);
    let unstable_rate = if timing.is_empty() {
        None
    } else {
        let realtime: Vec<f64> = timing.iter().map(|value| value / clock_rate).collect();
        let mean_value = mean(&realtime).unwrap_or_default();
        Some(
            10.0 * (realtime
                .iter()
                .map(|value| (value - mean_value).powi(2))
                .sum::<f64>()
                / realtime.len() as f64)
                .sqrt(),
        )
    };
    let late_ratio = if timing.is_empty() {
        None
    } else {
        Some(timing.iter().filter(|value| **value > 0.0).count() as f64 / timing.len() as f64)
    };
    AnalysisSummary {
        accuracy,
        great,
        ok,
        meh,
        miss,
        average_timing_error_ms,
        median_timing_error_ms,
        unstable_rate,
        average_aim_error: mean(&aim),
        late_ratio,
        analyzed_objects: total,
    }
}

fn mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        None
    } else {
        Some(values.iter().sum::<f64>() / values.len() as f64)
    }
}
fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let center = sorted.len() / 2;
    Some(if sorted.len() % 2 == 0 {
        (sorted[center - 1] + sorted[center]) / 2.0
    } else {
        sorted[center]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(time: f64, x: f64, y: f64) -> PressEvent {
        PressEvent {
            time,
            x,
            y,
            key: "Left",
        }
    }

    #[test]
    fn od_five_windows_match_lazer() {
        let windows = hit_windows(5.0);
        assert_eq!(windows.great, 49.5);
        assert_eq!(windows.ok, 99.5);
        assert_eq!(windows.meh, 149.5);
    }

    #[test]
    fn directional_error_distinguishes_overaim() {
        let (longitudinal, lateral) = directional_error((0.0, 0.0), (100.0, 0.0), (112.0, 5.0));
        assert_eq!(longitudinal, Some(12.0));
        assert_eq!(lateral, Some(5.0));
    }

    #[test]
    fn temporal_matcher_chooses_nearest_valid_press_and_consumes_it() {
        let presses = vec![
            press(900.0, 100.0, 100.0),
            press(990.0, 100.0, 100.0),
            press(1_010.0, 100.0, 100.0),
        ];
        let mut matcher = TemporalPressMatcher::new(&presses);

        let first = matcher.match_object(1_000.0, 100.0, 100.0, 20.0, 150.0, 400.0);
        let second = matcher.match_object(1_000.0, 100.0, 100.0, 20.0, 150.0, 400.0);

        assert_eq!(first, (Some(1), Some(1)));
        assert_eq!(second, (Some(2), Some(2)));
    }

    #[test]
    fn temporal_matcher_keeps_position_miss_for_diagnosis() {
        let presses = vec![press(1_020.0, 300.0, 300.0)];
        let mut matcher = TemporalPressMatcher::new(&presses);

        let result = matcher.match_object(1_000.0, 100.0, 100.0, 20.0, 150.0, 400.0);

        assert_eq!(result, (None, Some(0)));
    }

    #[test]
    fn temporal_matcher_discards_inputs_older_than_future_windows() {
        let presses = vec![
            press(0.0, 100.0, 100.0),
            press(1_000.0, 100.0, 100.0),
            press(2_000.0, 100.0, 100.0),
        ];
        let mut matcher = TemporalPressMatcher::new(&presses);

        assert_eq!(
            matcher.match_object(1_000.0, 100.0, 100.0, 20.0, 150.0, 400.0),
            (Some(1), Some(1))
        );
        assert_eq!(matcher.left, 1);
        assert_eq!(
            matcher.match_object(2_000.0, 100.0, 100.0, 20.0, 150.0, 400.0),
            (Some(2), Some(2))
        );
        assert_eq!(matcher.left, 2);
    }

    #[test]
    fn temporal_matcher_work_scales_with_local_candidates() {
        let presses: Vec<_> = (0..10_000)
            .map(|index| press(index as f64 * 500.0, 100.0, 100.0))
            .collect();
        let mut matcher = TemporalPressMatcher::new(&presses);

        for index in 0..10_000 {
            let result =
                matcher.match_object(index as f64 * 500.0, 100.0, 100.0, 20.0, 150.0, 400.0);
            assert_eq!(result.0, Some(index));
        }

        assert!(matcher.inspected_candidates <= presses.len() * 2);
    }
}

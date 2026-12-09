use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const LIBRARY_FILE: &str = "radio-library.json";

// The folder that holds vi-radio.exe, even when the caller lives in bin/.
pub fn install_root() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if dir.file_name().and_then(|name| name.to_str()) == Some("bin") {
        dir.parent().map(Path::to_path_buf).unwrap_or(dir)
    } else {
        dir
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("VI_RADIO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| install_root().join("data"))
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Cue {
    #[serde(default)]
    pub at_ms: u64,
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Track {
    pub id: String,
    pub duration_ms: u64,
    pub cues: Vec<Cue>,
}

#[derive(Clone, Deserialize)]
pub struct Program {
    pub source: Source,
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub mix: Option<Track>,
}

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub enum Source {
    #[default]
    YouTube,
    Bilibili,
}

#[derive(Clone, Deserialize)]
pub struct Station {
    pub id: String,
    pub name: String,
    pub cover: PathBuf,
    pub programs: Vec<Program>,
    #[serde(default)]
    pub pending: Vec<Cue>,
}

impl Station {
    pub fn listed(&self, source: Source, mix: bool) -> bool {
        self.tracks(source, mix).is_some()
            || (source == Source::YouTube
                && !mix
                && self.programs.is_empty()
                && !self.pending.is_empty())
    }

    pub fn tracks(&self, source: Source, mix: bool) -> Option<&[Track]> {
        let program = self.programs.iter().find(|p| p.source == source)?;
        if mix {
            program
                .mix
                .as_ref()
                .map(std::slice::from_ref)
                .or_else(|| (program.tracks.len() == 1).then_some(program.tracks.as_slice()))
        } else {
            Some(&program.tracks)
        }
    }
}

pub fn locate(tracks: &[Track], epoch: i64, now: i64) -> (usize, u64) {
    let total: i128 = tracks.iter().map(|t| i128::from(t.duration_ms)).sum();
    let mut pos = (i128::from(now) - i128::from(epoch)).rem_euclid(total) as u64;
    for (i, t) in tracks.iter().enumerate() {
        if pos < t.duration_ms {
            return (i, pos);
        }
        pos -= t.duration_ms;
    }
    unreachable!("positive validated track durations")
}

impl Track {
    pub fn cue(&self, ms: u64) -> &Cue {
        &self.cues[self.cues.partition_point(|c| c.at_ms <= ms) - 1]
    }
}

#[derive(Clone, Deserialize)]
pub struct LocalTrack {
    pub path: PathBuf,
    pub title: String,
    #[serde(default)]
    pub artist: String,
}

#[derive(Deserialize)]
pub struct Library {
    pub epoch_ms: i64,
    pub stations: Vec<Station>,
    #[serde(default)]
    pub local: Vec<LocalTrack>,
}

impl Library {
    pub fn parse(data: &str, base: &Path) -> Result<Self, String> {
        let mut lib: Self = serde_json::from_str(data).map_err(|e| e.to_string())?;
        let mut ids = std::collections::HashSet::new();
        for s in &mut lib.stations {
            if s.id.is_empty()
                || !ids.insert(s.id.clone())
                || (s.programs.is_empty() && s.pending.is_empty())
            {
                return Err(format!("无效的电台标识：{}", s.id));
            }
            s.cover = base.join(&s.cover);
            for p in &s.programs {
                if p.tracks.is_empty() {
                    return Err(format!("{} 的节目表为空", s.name));
                }
                for t in p.tracks.iter().chain(&p.mix) {
                    let valid_id = match p.source {
                        Source::YouTube => {
                            t.id.len() == 11
                                && t.id
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                        }
                        Source::Bilibili => {
                            t.id.len() == 12
                                && t.id.starts_with("BV")
                                && t.id.bytes().all(|b| b.is_ascii_alphanumeric())
                        }
                    };
                    if !valid_id
                        || t.duration_ms == 0
                        || t.duration_ms > i64::MAX as u64
                        || t.cues.first().map(|c| c.at_ms) != Some(0)
                        || t.cues.windows(2).any(|c| c[0].at_ms >= c[1].at_ms)
                        || t.cues.last().unwrap().at_ms >= t.duration_ms
                    {
                        return Err(format!("{} 的音源、时长或时间戳无效：{}", s.name, t.id));
                    }
                }
            }
        }
        for t in &mut lib.local {
            t.path = base.join(&t.path);
        }
        Ok(lib)
    }

    pub fn load(dir: &Path) -> Result<Self, String> {
        let path = dir.join(LIBRARY_FILE);
        if !path.exists() {
            fs::create_dir_all(dir.join("covers")).map_err(|e| e.to_string())?;
            #[cfg(feature = "desktop")]
            for (name, bytes) in super::COVERS {
                fs::write(dir.join("covers").join(format!("{name}.png")), bytes)
                    .map_err(|e| e.to_string())?;
            }
            fs::write(&path, include_bytes!("../assets/library.json"))
                .map_err(|e| e.to_string())?;
        }
        Self::parse(&fs::read_to_string(path).map_err(|e| e.to_string())?, dir)
    }
}

pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn broadcast_boundaries_and_invalid_cues() {
        let data = include_str!("../assets/library.json");
        let lib = Library::parse(data, Path::new(".")).unwrap();
        let tracks = &lib.stations[2].programs[0].tracks;
        let total = tracks.iter().map(|t| t.duration_ms).sum::<u64>();
        assert_eq!(
            locate(tracks, 9000, 9000 + tracks[0].duration_ms as i64),
            (1, 0)
        );
        assert_eq!(locate(tracks, 9000, 9000 + total as i64), (0, 0));
        assert_eq!(
            locate(tracks, 9000, 8999),
            (tracks.len() - 1, tracks.last().unwrap().duration_ms - 1)
        );
        let mut invalid: serde_json::Value = serde_json::from_str(data).unwrap();
        invalid["stations"][2]["programs"][0]["tracks"][0]["duration_ms"] = 0.into();
        assert!(Library::parse(&invalid.to_string(), Path::new(".")).is_err());
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn first_launch_installs_the_station_catalog() {
        let dir = std::env::temp_dir().join(format!(
            "vi-radio-catalog-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let lib = Library::load(&dir).unwrap();
        assert_eq!(lib.stations.len(), 24);
        assert_eq!(lib.stations[2].id, "flash-fm");
        let mut scheduled = 0;
        let mut pending = 0;
        let mut talk = Vec::new();
        for station in &lib.stations {
            let (_, cover) = crate::COVERS
                .iter()
                .find(|(id, _)| *id == station.id)
                .unwrap();
            assert_eq!(fs::read(&station.cover).unwrap().as_slice(), *cover);
            assert!(station.listed(Source::YouTube, false));
            assert!(!station.listed(Source::YouTube, true));
            assert!(!station.listed(Source::Bilibili, false));
            if let Some(tracks) = station.tracks(Source::YouTube, false) {
                scheduled += tracks.len();
            } else {
                talk.push(station.id.as_str());
            }
            pending += station.pending.len();
        }
        assert_eq!(talk, ["the-wipe", "wktt"]);
        assert_eq!((scheduled, pending), (838, 25));
        let custom = r#"{"epoch_ms":1,"stations":[],"local":[]}"#;
        fs::write(dir.join(LIBRARY_FILE), custom).unwrap();
        assert_eq!(Library::load(&dir).unwrap().epoch_ms, 1);
        fs::remove_dir_all(dir).unwrap();
    }
}

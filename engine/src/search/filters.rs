//! Song prefilters (DESIGN §3 Prefilter).

use super::Filters;
use crate::model::Song;

impl Filters {
    /// True when no filter constraint is active.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.tempo_min.is_none()
            && self.tempo_max.is_none()
            && self.keys.as_ref().is_none_or(Vec::is_empty)
            && self.time_signatures.as_ref().is_none_or(Vec::is_empty)
            && self.genres.as_ref().is_none_or(Vec::is_empty)
            && self.instruments.as_ref().is_none_or(Vec::is_empty)
    }
}

impl Filters {
    /// Requested instrument families, if any.
    pub fn instrument_list(&self) -> Option<&[String]> {
        self.instruments.as_deref().filter(|v| !v.is_empty())
    }

    /// True when a constraint other than instruments is set (those need a per-line mask;
    /// instruments are answered with line ranges, see `Catalog::instrument_ranges`).
    pub fn has_non_instrument(&self) -> bool {
        !Filters {
            instruments: None,
            ..self.clone()
        }
        .is_empty()
    }
}

/// Does `song` pass `filters`? Empty lists mean "no constraint".
pub fn song_passes(song: &Song, f: &Filters) -> bool {
    if f.tempo_min.is_some() || f.tempo_max.is_some() {
        let Some(t) = song.tempo else { return false };
        if f.tempo_min.is_some_and(|m| t < m) || f.tempo_max.is_some_and(|m| t > m) {
            return false;
        }
    }
    if let Some(keys) = f.keys.as_ref().filter(|k| !k.is_empty()) {
        let Some(sk) = song.key else { return false };
        if !keys
            .iter()
            .any(|k| k.fifths == sk.fifths && (k.mode.is_none() || k.mode == sk.mode))
        {
            return false;
        }
    }
    if let Some(ts) = f.time_signatures.as_ref().filter(|t| !t.is_empty()) {
        let Some(st) = song.time_sig else {
            return false;
        };
        if !ts.contains(&st) {
            return false;
        }
    }
    if let Some(gs) = f.genres.as_ref().filter(|g| !g.is_empty()) {
        let hit = gs.iter().any(|g| {
            let g = g.trim().to_lowercase();
            song.meta.genres.iter().any(|sg| sg.to_lowercase() == g)
        });
        if !hit {
            return false;
        }
    }
    if let Some(is) = f.instruments.as_ref().filter(|i| !i.is_empty()) {
        let hit = is.iter().any(|i| {
            let i = i.trim().to_lowercase();
            song.meta.instruments.contains(&i)
        });
        if !hit {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Format, KeyMode, KeySig, SongMeta, TimeSig};

    fn song(tempo: Option<f32>, key: Option<KeySig>, ts: Option<TimeSig>, genres: &[&str]) -> Song {
        Song {
            idx: 0,
            id: "s".into(),
            meta: SongMeta {
                title: "S".into(),
                composer: None,
                genres: genres.iter().map(|s| s.to_string()).collect(),
                instruments: vec!["piano".into(), "solo piano".into()],
            },
            format: Format::Midi,
            path: "s.mid".into(),
            key,
            time_sig: ts,
            tempo,
            measure_count: 1,
            measure_labels: vec!["1".into()],
            lines: vec![],
            themes: vec![],
        }
    }

    #[test]
    fn filters() {
        let c_major = KeySig {
            fifths: 0,
            mode: Some(KeyMode::Major),
        };
        let s = song(
            Some(100.0),
            Some(c_major),
            Some(TimeSig {
                beats: 3,
                beat_type: 4,
            }),
            &["classical"],
        );
        let none = song(None, None, None, &[]);
        let mut f = Filters::default();
        assert!(song_passes(&s, &f) && song_passes(&none, &f));
        f.tempo_min = Some(100.0);
        f.tempo_max = Some(120.0);
        assert!(song_passes(&s, &f));
        assert!(
            !song_passes(&none, &f),
            "unknown tempo excluded when tempo filter set"
        );
        f.tempo_min = Some(101.0);
        assert!(!song_passes(&s, &f));
        let mut f = Filters {
            keys: Some(vec![KeySig {
                fifths: 0,
                mode: None,
            }]),
            ..Default::default()
        };
        assert!(song_passes(&s, &f));
        f.keys = Some(vec![KeySig {
            fifths: 0,
            mode: Some(KeyMode::Minor),
        }]);
        assert!(!song_passes(&s, &f));
        let f = Filters {
            time_signatures: Some(vec![TimeSig {
                beats: 3,
                beat_type: 4,
            }]),
            ..Default::default()
        };
        assert!(song_passes(&s, &f) && !song_passes(&none, &f));
        let f = Filters {
            time_signatures: Some(vec![TimeSig {
                beats: 6,
                beat_type: 8,
            }]),
            ..Default::default()
        };
        assert!(!song_passes(&s, &f));
        let f = Filters {
            genres: Some(vec!["Baroque".into(), "CLASSICAL".into()]),
            ..Default::default()
        };
        assert!(song_passes(&s, &f) && !song_passes(&none, &f));
        let f = Filters {
            genres: Some(vec![]),
            ..Default::default()
        };
        assert!(song_passes(&none, &f));
        let f = Filters {
            instruments: Some(vec!["Strings".into(), "solo piano".into()]),
            ..Default::default()
        };
        assert!(!f.is_empty() && song_passes(&s, &f));
        let f = Filters {
            instruments: Some(vec!["strings".into()]),
            ..Default::default()
        };
        assert!(!song_passes(&s, &f));
    }
}

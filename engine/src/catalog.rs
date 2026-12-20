//! The in-memory catalog: songs, lines, indexes and facets.

use crate::index::{AbsIndex, NgramIndex};
use crate::ingest::{self, LoadedFile};
use crate::model::{KeySig, Line, Song, TimeSig};
use crate::themes;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, Default)]
pub struct Facets {
    pub genres: Vec<(String, usize)>,
    pub instruments: Vec<(String, usize)>,
    pub keys: Vec<(KeySig, usize)>,
    pub time_signatures: Vec<(TimeSig, usize)>,
    pub tempo: Option<(f32, f32)>,
    pub composers: Vec<(String, usize)>,
}

/// A run of consecutive songs sharing one instrument set, and the line ids they own.
/// Songs are stored grouped by instrument set, so an instrument filter is a few line ranges
/// and each (line-sorted) posting list can be sliced to them instead of scanned.
#[derive(Debug, Clone, PartialEq)]
pub struct LineGroup {
    pub instruments: Vec<String>,
    pub lines: Range<u32>,
    /// Notes in these lines (≈ postings in either index).
    pub notes: usize,
}

/// Storage order for songs: solo piano first, then by instrument set (stable otherwise).
fn instrument_order(instruments: &[String]) -> (bool, String) {
    (
        !instruments
            .iter()
            .any(|i| i == ingest::instruments::SOLO_PIANO),
        instruments.join(","),
    )
}

/// Runs of consecutive songs with the same instrument set. Correct for any song order
/// (an unsorted catalog just has more, shorter runs).
pub fn line_groups(songs: &[Song], lines: &[Line]) -> Vec<LineGroup> {
    let mut groups: Vec<LineGroup> = Vec::new();
    for s in songs {
        let (Some(&first), Some(&last)) = (s.lines.first(), s.lines.last()) else {
            continue;
        };
        let notes: usize = s.lines.iter().map(|&l| lines[l as usize].notes.len()).sum();
        let contiguous = s.lines.windows(2).all(|w| w[1] == w[0] + 1);
        match groups.last_mut() {
            Some(g)
                if contiguous && g.lines.end == first && g.instruments == s.meta.instruments =>
            {
                g.lines.end = last + 1;
                g.notes += notes;
            }
            _ if contiguous => groups.push(LineGroup {
                instruments: s.meta.instruments.clone(),
                lines: first..last + 1,
                notes,
            }),
            _ => {
                // Not expected (lines are assigned per song), but stay correct.
                for &l in &s.lines {
                    groups.push(LineGroup {
                        instruments: s.meta.instruments.clone(),
                        lines: l..l + 1,
                        notes: lines[l as usize].notes.len(),
                    });
                }
            }
        }
    }
    groups
}

pub struct Catalog {
    pub songs: Vec<Song>,
    pub lines: Vec<Line>,
    pub groups: Vec<LineGroup>,
    pub interval_idx: NgramIndex,
    pub abs_idx: AbsIndex,
    pub facets: Facets,
    pub by_id: FxHashMap<String, u32>,
    pub note_count: usize,
    pub build_ms: u64,
}

/// Slug of a file stem: lowercase ASCII alphanumerics separated by single dashes.
pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "song".to_string()
    } else {
        out
    }
}

fn sorted_counts<K: Ord + Clone>(m: BTreeMap<K, usize>) -> Vec<(K, usize)> {
    let mut v: Vec<(K, usize)> = m.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

impl Catalog {
    /// Load and index every score in `dir`.
    pub fn build(dir: &Path) -> anyhow::Result<Catalog> {
        let (cat, _stats) = Self::build_with_stats(dir)?;
        Ok(cat)
    }

    /// Load and index every score in `dir`, also returning ingestion stats.
    pub fn build_with_stats(dir: &Path) -> anyhow::Result<(Catalog, ingest::LoadStats)> {
        let t = Instant::now();
        let t_load = Instant::now();
        let (files, stats) = ingest::load_corpus_with_stats(dir)
            .map_err(|e| anyhow::anyhow!("cannot read corpus dir {}: {e}", dir.display()))?;
        let load_ms = t_load.elapsed().as_millis();
        let mut cat = Catalog::from_files(files);
        let total_ms = t.elapsed().as_millis() as u64;
        tracing::info!(load_ms = load_ms as u64, total_ms, "catalog build complete");
        cat.build_ms = total_ms;
        Ok((cat, stats))
    }

    /// Build a catalog from already-parsed files.
    pub fn from_files(files: Vec<LoadedFile>) -> Catalog {
        let t = Instant::now();
        let t_lines = Instant::now();
        // Lines and features per song, in parallel.
        let mut per_song: Vec<(LoadedFile, Vec<Line>)> = files
            .into_par_iter()
            .map(|f| {
                let lines = ingest::split_lines(&f.score);
                (f, lines)
            })
            .collect();
        // Group songs by instrument set (see `LineGroup`); stable, so path order is kept within.
        per_song.sort_by_cached_key(|(f, _)| instrument_order(&f.meta.instruments));
        let lines_ms = t_lines.elapsed().as_millis();

        let t_assemble = Instant::now();
        let mut songs = Vec::with_capacity(per_song.len());
        let mut lines: Vec<Line> = Vec::new();
        let mut by_id: FxHashMap<String, u32> = FxHashMap::default();
        // Count slugified stem occurrences so colliding stems derive stable IDs from rel_path.
        let mut stem_counts: FxHashMap<String, usize> = FxHashMap::default();
        for (f, _) in &per_song {
            *stem_counts.entry(slugify(&f.stem)).or_insert(0) += 1;
        }
        for (f, song_lines) in per_song {
            let idx = songs.len() as u32;
            let stem_slug = slugify(&f.stem);
            let base = if stem_counts.get(&stem_slug).copied().unwrap_or(0) > 1 {
                let rel_no_ext = f.rel_path.with_extension("");
                let rel_str = ingest::rel_path_display(&rel_no_ext);
                if rel_str.is_empty() {
                    stem_slug
                } else {
                    slugify(&rel_str)
                }
            } else {
                stem_slug
            };
            let mut id = base.clone();
            let mut n = 2;
            while by_id.contains_key(&id) {
                id = format!("{base}-{n}");
                n += 1;
            }
            by_id.insert(id.clone(), idx);
            let mut line_ids = Vec::with_capacity(song_lines.len());
            for mut l in song_lines {
                l.id = lines.len() as u32;
                l.song = idx;
                line_ids.push(l.id);
                lines.push(l);
            }
            songs.push(Song {
                idx,
                id,
                meta: f.meta,
                format: f.score.format,
                path: f.path,
                key: f.score.key,
                time_sig: f.score.time_sig,
                tempo: f.score.tempo,
                measure_count: f.score.measure_count,
                measure_labels: f.score.measure_labels,
                lines: line_ids,
                themes: vec![],
            });
        }
        let assemble_ms = t_assemble.elapsed().as_millis();

        let t_themes = Instant::now();
        // Themes per song, in parallel.
        let all_themes: Vec<_> = songs
            .par_iter()
            .map(|s| {
                let ls: Vec<&Line> = s.lines.iter().map(|&i| &lines[i as usize]).collect();
                themes::detect_themes(&ls)
            })
            .collect();
        for (s, th) in songs.iter_mut().zip(all_themes) {
            s.themes = th;
        }
        let themes_ms = t_themes.elapsed().as_millis();

        let t_index = Instant::now();
        // Build sequentially (each index already parallelizes internally with rayon) to avoid
        // holding both temporary sort buffers in RAM at the same time.
        let interval_idx = NgramIndex::build_intervals(&lines);
        let abs_idx = NgramIndex::build_absolute(&lines);
        let index_ms = t_index.elapsed().as_millis();
        let facets = Self::compute_facets(&songs);
        let groups = line_groups(&songs, &lines);
        let note_count = lines.iter().map(|l| l.notes.len()).sum();
        tracing::info!(
            songs = songs.len(),
            lines = lines.len(),
            notes = note_count,
            grams = interval_idx.len(),
            lines_ms = lines_ms as u64,
            assemble_ms = assemble_ms as u64,
            themes_ms = themes_ms as u64,
            index_ms = index_ms as u64,
            "catalog built"
        );
        Catalog {
            songs,
            lines,
            groups,
            interval_idx,
            abs_idx,
            facets,
            by_id,
            note_count,
            build_ms: t.elapsed().as_millis() as u64,
        }
    }

    fn compute_facets(songs: &[Song]) -> Facets {
        let mut genres = BTreeMap::new();
        let mut instruments = BTreeMap::new();
        let mut keys = BTreeMap::new();
        let mut tsigs = BTreeMap::new();
        let mut composers = BTreeMap::new();
        let mut tempo: Option<(f32, f32)> = None;
        for s in songs {
            let mut gs: Vec<String> = s.meta.genres.iter().map(|g| g.to_lowercase()).collect();
            gs.sort();
            gs.dedup();
            for g in gs {
                *genres.entry(g).or_insert(0) += 1;
            }
            for i in &s.meta.instruments {
                *instruments.entry(i.clone()).or_insert(0) += 1;
            }
            if let Some(k) = s.key {
                let mode = k.mode.map(|m| m as u8);
                *keys.entry((k.fifths, mode)).or_insert(0) += 1;
            }
            if let Some(t) = s.time_sig {
                *tsigs.entry((t.beats, t.beat_type)).or_insert(0) += 1;
            }
            if let Some(c) = &s.meta.composer {
                *composers.entry(c.clone()).or_insert(0) += 1;
            }
            if let Some(t) = s.tempo {
                tempo = Some(match tempo {
                    None => (t, t),
                    Some((a, b)) => (a.min(t), b.max(t)),
                });
            }
        }
        use crate::model::KeyMode;
        Facets {
            genres: sorted_counts(genres),
            instruments: sorted_counts(instruments),
            keys: sorted_counts(keys)
                .into_iter()
                .map(|((fifths, mode), c)| {
                    let mode = mode.map(|m| {
                        if m == KeyMode::Major as u8 {
                            KeyMode::Major
                        } else {
                            KeyMode::Minor
                        }
                    });
                    (KeySig { fifths, mode }, c)
                })
                .collect(),
            time_signatures: sorted_counts(tsigs)
                .into_iter()
                .map(|((beats, beat_type), c)| (TimeSig { beats, beat_type }, c))
                .collect(),
            tempo,
            composers: sorted_counts(composers),
        }
    }

    /// Line ranges (sorted, merged) of the songs that have any of `instruments`, and their notes.
    pub fn instrument_ranges(&self, instruments: &[String]) -> (Vec<Range<u32>>, usize) {
        let wanted: Vec<String> = instruments
            .iter()
            .map(|i| i.trim().to_lowercase())
            .collect();
        let mut ranges: Vec<Range<u32>> = Vec::new();
        let mut notes = 0;
        for g in &self.groups {
            if !g.instruments.iter().any(|i| wanted.contains(i)) {
                continue;
            }
            notes += g.notes;
            match ranges.last_mut() {
                Some(r) if r.end == g.lines.start => r.end = g.lines.end,
                _ => ranges.push(g.lines.clone()),
            }
        }
        (ranges, notes)
    }

    pub fn song(&self, id: &str) -> Option<&Song> {
        self.by_id.get(id).map(|&i| &self.songs[i as usize])
    }

    pub fn line(&self, id: u32) -> Option<&Line> {
        self.lines.get(id as usize)
    }

    pub fn song_lines<'a>(&'a self, song: &'a Song) -> impl Iterator<Item = &'a Line> + 'a {
        song.lines.iter().map(move |&i| &self.lines[i as usize])
    }

    /// The top line of a song (falls back to its first line).
    pub fn top_line<'a>(&'a self, song: &'a Song) -> Option<&'a Line> {
        self.song_lines(song)
            .find(|l| l.is_top)
            .or_else(|| self.song_lines(song).next())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slugify("Happy BDAY"), "happy-bday");
        assert_eq!(
            slugify("Twinkle Twinkle Little Star (MIDI Version)"),
            "twinkle-twinkle-little-star-midi-version"
        );
        assert_eq!(slugify("--"), "song");
    }

    fn song_with(idx: u32, instruments: &[&str], lines: std::ops::Range<u32>) -> Song {
        Song {
            idx,
            id: format!("s{idx}"),
            meta: crate::model::SongMeta {
                instruments: instruments.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            },
            format: crate::model::Format::Musicxml,
            path: Default::default(),
            key: None,
            time_sig: None,
            tempo: None,
            measure_count: 1,
            measure_labels: vec![],
            lines: lines.collect(),
            themes: vec![],
        }
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn instrument_groups_become_merged_line_ranges() {
        let line = |id: u32| Line {
            id,
            song: 0,
            kind: crate::model::LineKind::Skyline,
            part: None,
            staff: None,
            voice: None,
            track: None,
            is_top: true,
            notes: vec![
                crate::model::Note {
                    onset: 0.0,
                    dur: 1.0,
                    beat: 0.0,
                    measure: 1,
                    pitch: 60,
                };
                5
            ],
            ivals: vec![],
            rhythm: vec![],
        };
        let lines: Vec<Line> = (0..7).map(line).collect();
        let songs = vec![
            song_with(0, &["piano", "solo piano"], 0..2),
            song_with(1, &["piano", "solo piano"], 2..3),
            song_with(2, &["piano", "strings"], 3..5),
            song_with(3, &["strings"], 5..7),
        ];
        let groups = line_groups(&songs, &lines);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].lines, 0..3);
        assert_eq!(groups[0].notes, 15);
        let cat = Catalog {
            songs,
            lines,
            groups,
            interval_idx: Default::default(),
            abs_idx: Default::default(),
            facets: Default::default(),
            by_id: Default::default(),
            note_count: 35,
            build_ms: 0,
        };
        assert_eq!(cat.instrument_ranges(&["Piano".into()]), (vec![0..5], 25));
        assert_eq!(cat.instrument_ranges(&["strings".into()]), (vec![3..7], 20));
        assert_eq!(
            cat.instrument_ranges(&["solo piano".into()]),
            (vec![0..3], 15)
        );
        assert_eq!(cat.instrument_ranges(&["voice".into()]), (vec![], 0));
    }
}

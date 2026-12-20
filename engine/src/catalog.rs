//! The in-memory catalog: songs, lines, indexes and facets.

use crate::index::{AbsIndex, NgramIndex};
use crate::ingest::{self, LoadedFile};
use crate::model::{KeySig, Line, Song, TimeSig};
use crate::themes;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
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

pub struct Catalog {
    pub songs: Vec<Song>,
    pub lines: Vec<Line>,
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
        let per_song: Vec<(LoadedFile, Vec<Line>)> = files
            .into_par_iter()
            .map(|f| {
                let lines = ingest::split_lines(&f.score);
                (f, lines)
            })
            .collect();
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
}

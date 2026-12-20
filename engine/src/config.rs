//! All tuning constants (see docs/DESIGN.md §3).

/// Interval clamp for features.
pub const IVAL_CLAMP: i32 = 31;
/// Rhythm bucket clamp.
pub const RHYTHM_CLAMP: i32 = 4;
/// Minimum inter-onset interval (quarters) used to avoid log of zero.
pub const MIN_IOI: f64 = 1.0 / 64.0;

/// Lines with fewer notes are dropped.
pub const MIN_LINE_NOTES: usize = 4;

/// Query limits (pitched notes).
pub const MIN_QUERY_NOTES: usize = 4;
pub const MAX_QUERY_NOTES: usize = 64;

/// Interval n-gram size (intervals) and absolute n-gram size (notes).
pub const IVAL_GRAM: usize = 3;
pub const ABS_GRAM: usize = 4;

/// Candidate generation.
pub const DIAG_SPREAD: i32 = 2;
pub const MAX_CANDIDATES: usize = 300;
pub const BRUTE_FORCE_MAX_NOTES: usize = 500_000;
pub const MIN_GRAMS_FOR_INDEX: usize = 2;
pub const WINDOW_PAD: usize = 8;
/// Skip ultra-common query grams above this posting-list length when at least
/// `MIN_ACTIVE_GRAMS` rarer grams are present (avoids scanning huge lists like `[0,0,0]`).
pub const MAX_GRAM_POSTINGS: usize = 100_000;
pub const MIN_ACTIVE_GRAMS: usize = 3;
/// Bounded fuzzy retrieval for short queries; leaves the long-query path unchanged.
pub const SHORT_QUERY_NOTES: usize = 8;
pub const SHORT_CANDIDATES: usize = 900;
pub const SHORT_MAX_LIST: usize = 50_000;
pub const SHORT_POSTINGS_BUDGET: usize = 400_000;
/// The candidate limits above were tuned on an index of about this many postings (16k solo
/// piano songs). Larger indexes scale them up proportionally (see `search::candidates::scale`),
/// so common grams aren't skipped and the right song isn't crowded out of the candidate set.
pub const CANDIDATE_SCALE_POSTINGS: usize = 17_000_000;

/// Smith–Waterman substitution scores and affine gaps.
pub const SUB_EXACT: f32 = 2.0;
pub const SUB_NEAR: f32 = 1.0;
pub const SUB_SAME_SIGN: f32 = 0.0;
pub const SUB_MISMATCH: f32 = -1.0;
pub const GAP_OPEN: f32 = -1.5;
pub const GAP_EXTEND: f32 = -0.5;

/// Score weights.
pub const W_PITCH: f64 = 0.75;
pub const W_RHYTHM: f64 = 0.25;
pub const W_BASE: f64 = 0.85;
pub const W_THEME: f64 = 0.10;
pub const W_TOP: f64 = 0.05;
pub const MIN_SCORE: f64 = 0.40;
pub const MIN_PITCH_SCORE: f64 = 0.5;
/// Rhythm score used when the query carries no rhythm information.
pub const NO_RHYTHM_SCORE: f64 = 0.5;

/// Result limits.
pub const DEFAULT_LIMIT: usize = 20;
pub const MAX_LIMIT: usize = 100;
/// Accepted for API compatibility; results are now one per song (repeats are grouped, see below).
pub const DEFAULT_MAX_PER_SONG: usize = 3;
/// Brute-force verification keeps up to this many alignments per line, so repeats can be counted.
pub const HITS_PER_LINE: usize = 8;

/// Repeats: other non-overlapping matches in the same song count as repeats when they score
/// within this margin of the song's best match.
pub const REPEAT_SCORE_MARGIN: f64 = 0.05;
/// Ranking bonus per extra repeat, and how many extra repeats can add to it.
pub const REPEAT_BOOST: f64 = 0.005;
pub const REPEAT_BOOST_MAX_EXTRA: usize = 4;

/// Themes.
pub const THEME_GRAM: usize = 6;
pub const THEME_MIN_NOTES: usize = 7;
pub const THEME_MIN_DISTINCT: usize = 2;
pub const THEME_MERGE_OVERLAP: f64 = 0.5;
pub const MAX_THEMES: usize = 8;

//! PDMX dataset importer (`PDMX.csv` + extracted `.mxl` tree -> corpus dir + `.meta.json`).

use super::lines::split_lines;
use super::musicxml::{ScoreMetadata, ScorePartInfo, parse_musicxml_with_parts};
use super::mxl::read_mxl;
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct PdmxImportOptions {
    pub csv: PathBuf,
    pub mxl_root: PathBuf,
    pub out: PathBuf,
    pub limit: Option<usize>,
    /// Allow non-piano keyboard instruments (harpsichord, organ, celesta, clavichord, clavinet).
    pub allow_keyboard: bool,
    /// Keep every instrumentation, not only solo piano.
    pub all_instruments: bool,
    /// Drop other arrangements of the same song (melody fingerprint + title), keeping the most
    /// popular one.
    pub content_dedup: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PdmxImportStats {
    pub rows_seen: usize,
    pub rows_kept: usize,
    pub dropped_license_conflict: usize,
    pub dropped_duplicate: usize,
    pub dropped_same_song: usize,
    pub dropped_too_many_parts: usize,
    pub dropped_non_piano_program: usize,
    pub dropped_non_piano_instrument_name: usize,
    pub dropped_non_piano_title_keyword: usize,
    pub dropped_missing_mxl_path: usize,
    pub dropped_missing_mxl_file: usize,
    pub dropped_parse_failure: usize,
    pub dropped_no_usable_lines: usize,
    pub dropped_copy_error: usize,
    pub hard_linked: usize,
    pub copied: usize,
    pub hit_limit: bool,
}

impl PdmxImportStats {
    pub fn total_dropped(&self) -> usize {
        self.dropped_license_conflict
            + self.dropped_duplicate
            + self.dropped_same_song
            + self.dropped_too_many_parts
            + self.dropped_non_piano_program
            + self.dropped_non_piano_instrument_name
            + self.dropped_non_piano_title_keyword
            + self.dropped_missing_mxl_path
            + self.dropped_missing_mxl_file
            + self.dropped_parse_failure
            + self.dropped_no_usable_lines
            + self.dropped_copy_error
    }

    pub fn print_summary(&self) {
        println!(
            "PDMX import summary{}:",
            if self.hit_limit {
                " (stopped at --limit)"
            } else {
                ""
            }
        );
        println!("  rows seen:                        {:>7}", self.rows_seen);
        println!("  rows kept:                        {:>7}", self.rows_kept);
        println!("    hard-linked:                    {:>7}", self.hard_linked);
        println!("    copied:                         {:>7}", self.copied);
        println!(
            "  rows dropped:                     {:>7}",
            self.total_dropped()
        );
        println!(
            "    license conflict:               {:>7}",
            self.dropped_license_conflict
        );
        println!(
            "    duplicate:                      {:>7}",
            self.dropped_duplicate
        );
        println!(
            "    same song, other arrangement:   {:>7}",
            self.dropped_same_song
        );
        println!(
            "    too many parts/staves:          {:>7}",
            self.dropped_too_many_parts
        );
        println!(
            "    non-piano by program:           {:>7}",
            self.dropped_non_piano_program
        );
        println!(
            "    non-piano by instrument name:   {:>7}",
            self.dropped_non_piano_instrument_name
        );
        println!(
            "    non-piano by title keyword:     {:>7}",
            self.dropped_non_piano_title_keyword
        );
        println!(
            "    missing mxl path:               {:>7}",
            self.dropped_missing_mxl_path
        );
        println!(
            "    missing mxl file:               {:>7}",
            self.dropped_missing_mxl_file
        );
        println!(
            "    parse failure:                  {:>7}",
            self.dropped_parse_failure
        );
        println!(
            "    no usable lines:                {:>7}",
            self.dropped_no_usable_lines
        );
        println!(
            "    copy/link error:                {:>7}",
            self.dropped_copy_error
        );
    }
}

/// High-level instrument classification used by the solo-piano filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstrumentClass {
    Piano,
    Keyboard,
    NonPiano,
    Unknown,
}

/// Specific reason a candidate row was rejected by the solo-piano filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterDropReason {
    TooManyParts,
    NonPianoProgram,
    NonPianoInstrumentName,
    NonPianoTitleKeyword,
    ParseFailure,
    NoUsableLines,
}

#[derive(Debug, Serialize)]
struct SidecarMeta {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    composer: Option<String>,
    genres: Vec<String>,
}

/// Classify a 0-based General MIDI program number (0..=127).
pub fn classify_gm_program(program_zero_based: u16) -> InstrumentClass {
    match program_zero_based {
        // Acoustic Grand, Bright Acoustic, Electric Grand, Honky-tonk, EP1, EP2
        0..=5 => InstrumentClass::Piano,
        // Harpsichord, Clavinet, Celesta
        6..=8 => InstrumentClass::Keyboard,
        // Drawbar, Percussive, Rock, Church, Reed Organ
        16..=20 => InstrumentClass::Keyboard,
        _ => InstrumentClass::NonPiano,
    }
}

/// Normalize text for token/phrase matching: lowercase, convert non-alphanumeric separators
/// to single spaces (keeping letters/digits from ASCII and Unicode).
fn normalize_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for c in raw.chars() {
        let lower = c.to_ascii_lowercase();
        if lower.is_alphanumeric() {
            out.push(lower);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if prev_space && !out.is_empty() {
        out.pop();
    }
    out
}

/// Check whether `haystack` (already normalized with single spaces) contains `phrase` on word boundaries.
fn contains_phrase(haystack: &str, phrase: &str) -> bool {
    if haystack.is_empty() || phrase.is_empty() {
        return false;
    }
    let hb = haystack.as_bytes();
    let pb = phrase.as_bytes();
    if pb.len() > hb.len() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(phrase) {
        let pos = start + rel;
        let end = pos + pb.len();
        let left_ok = pos == 0 || hb[pos - 1] == b' ';
        let right_ok = end == hb.len() || hb[end] == b' ';
        if left_ok && right_ok {
            return true;
        }
        start = pos + 1;
        if start >= hb.len() {
            break;
        }
    }
    false
}

/// Multi-word non-piano instrument phrases in part/instrument names.
const NON_PIANO_NAME_PHRASES: &[&str] = &[
    "double bass",
    "acoustic bass",
    "electric bass",
    "upright bass",
    "bass guitar",
    "bass clarinet",
    "bass trombone",
    "bass voice",
    "bass i",
    "bass ii",
    "english horn",
    "cor anglais",
    "french horn",
    "flauto di pan",
    "pan flute",
    "pan pipe",
    "tin whistle",
    "steel drum",
    "steel pan",
    "hand clap",
    "bass drum",
    "snare drum",
    "snare line",
    "hi hat",
    "ride cymbal",
    "crash cymbal",
    "choir aahs",
    "string ensemble",
    "solo treble",
    "treble voice",
    "tenor lead",
    "bari bass",
    "four hands",
    "4 hands",
    "six hands",
    "6 hands",
    "two pianos",
    "2 pianos",
    "piano 2",
    "pno 2",
    "piano ii",
    "piano iii",
    "piano iv",
];

/// Single-word non-piano instrument / vocal / ensemble tokens in part/instrument names.
const NON_PIANO_NAME_TOKENS: &[&str] = &[
    // Strings
    "violin",
    "violino",
    "violine",
    "violon",
    "viola",
    "alto",
    "cello",
    "violoncello",
    "contrabass",
    "fiddle",
    "guitar",
    "guitare",
    "gitarre",
    "guitarra",
    "ukulele",
    "uke",
    "banjo",
    "mandolin",
    "mandola",
    "lute",
    "sitar",
    "harp",
    "harpe",
    "harfe",
    "koto",
    "shamisen",
    "balalaika",
    "oud",
    "bouzouki",
    "zither",
    "dulcimer",
    "lyre",
    "strings",
    "string",
    "arco",
    "pizzicato",
    "pizz",
    // Woodwinds
    "flute",
    "flauto",
    "flöte",
    "flote",
    "piccolo",
    "recorder",
    "blockflöte",
    "fife",
    "whistle",
    "ocarina",
    "clarinet",
    "klarinette",
    "clarinetto",
    "clarinette",
    "oboe",
    "hautbois",
    "bassoon",
    "fagott",
    "fagotto",
    "basson",
    "contrabassoon",
    "sax",
    "saxophone",
    "saxophon",
    "panpipe",
    "panpipes",
    "bagpipe",
    "bagpipes",
    "shakuhachi",
    "duduk",
    "melodica",
    "kazoo",
    "woodwind",
    "woodwinds",
    // Brass
    "trumpet",
    "trompete",
    "trompette",
    "tromba",
    "cornet",
    "flugelhorn",
    "horn",
    "waldhorn",
    "trombone",
    "posaune",
    "tuba",
    "euphonium",
    "sousaphone",
    "brass",
    "bugle",
    // Percussion / Drums
    "drum",
    "drums",
    "drumset",
    "drumkit",
    "snare",
    "timpani",
    "cymbal",
    "cymbals",
    "hihat",
    "kick",
    "tom",
    "toms",
    "bongo",
    "conga",
    "djembe",
    "marimba",
    "xylophone",
    "vibraphone",
    "glockenspiel",
    "chime",
    "chimes",
    "bell",
    "bells",
    "cowbell",
    "tambourine",
    "triangle",
    "woodblock",
    "metronome",
    "percussion",
    "perc",
    "clap",
    "shaker",
    "cajon",
    "tabla",
    "steelpan",
    "kalimba",
    "mbira",
    "agogo",
    "crasher",
    "rimshot",
    "cabasa",
    "guiro",
    "clave",
    "claves",
    "maracas",
    "castanet",
    "castanets",
    // Vocal / Choir
    "voice",
    "voices",
    "vocal",
    "vocals",
    "voix",
    "gesang",
    "stimme",
    "sing",
    "singer",
    "singing",
    "choir",
    "chorus",
    "chor",
    "choral",
    "satb",
    "ssa",
    "ssaa",
    "ttbb",
    "sab",
    "soprano",
    "sopran",
    "mezzo",
    "contralto",
    "tenor",
    "tenore",
    "baritone",
    "bariton",
    "baryton",
    "bari",
    "basses",
    "cantor",
    "narrator",
    "soloist",
    "barbershop",
    // Free reed / misc
    "accordion",
    "akkordeon",
    "accordéon",
    "harmonica",
    "concertina",
    "bandoneon",
    "theremin",
    "synth",
    "synthesizer",
    "lead",
    "pad",
    "orchestra",
    "ensemble",
    "duet",
    "duo",
    "trio",
    "quartet",
    "quintet",
    "primo",
    "secondo",
];

/// Keyboard instruments gated behind `--allow-keyboard`.
const KEYBOARD_NAME_TOKENS: &[&str] = &[
    "harpsichord",
    "clavecin",
    "cembalo",
    "spinet",
    "virginal",
    "organ",
    "orgel",
    "orgue",
    "hammond",
    "harmonium",
    "celesta",
    "celeste",
    "clavinet",
    "clavichord",
];

/// Piano family names allowed by default.
const PIANO_NAME_TOKENS: &[&str] = &[
    "piano",
    "pianos",
    "pno",
    "pf",
    "klavier",
    "klaver",
    "clavier",
    "pianoforte",
    "fortepiano",
    "rhodes",
    "wurlitzer",
    "keyboard",
    "keyboards",
];

const PIANO_NAME_PHRASES: &[&str] = &[
    "grand piano",
    "acoustic piano",
    "acoustic grand",
    "bright piano",
    "electric piano",
    "honky tonk",
    "digital piano",
    "stage piano",
    "felt piano",
    "upright piano",
    "wide suitcase",
    "electric grand",
];

/// Classify a MusicXML `<part-name>`, `<score-instrument><instrument-name>`, or CSV track label.
pub fn classify_instrument_name(name: &str) -> InstrumentClass {
    let norm = normalize_text(name);
    if norm.is_empty() || norm == "na" {
        return InstrumentClass::Unknown;
    }

    // Reject explicit non-piano instruments/ensembles first (e.g. "Piano & Violin", "Voice and Piano").
    for phrase in NON_PIANO_NAME_PHRASES {
        if contains_phrase(&norm, phrase) {
            return InstrumentClass::NonPiano;
        }
    }
    let tokens: Vec<&str> = norm.split(' ').collect();
    for tok in &tokens {
        if NON_PIANO_NAME_TOKENS.contains(tok) {
            return InstrumentClass::NonPiano;
        }
    }

    // Check keyboard family (harpsichord, organ, celesta, clavichord, clavinet).
    for tok in &tokens {
        if KEYBOARD_NAME_TOKENS.contains(tok) {
            return InstrumentClass::Keyboard;
        }
    }

    // Check piano variants (including "Keyboard").
    for phrase in PIANO_NAME_PHRASES {
        if contains_phrase(&norm, phrase) {
            return InstrumentClass::Piano;
        }
    }
    for tok in &tokens {
        if PIANO_NAME_TOKENS.contains(tok) {
            return InstrumentClass::Piano;
        }
    }

    // Exact "grand" (without "piano") is occasionally used as a part name.
    if norm == "grand" {
        return InstrumentClass::Piano;
    }

    InstrumentClass::Unknown
}

fn is_hand_label(name: &str) -> bool {
    let norm = normalize_text(name);
    matches!(
        norm.as_str(),
        "rh" | "lh"
            | "r h"
            | "l h"
            | "right"
            | "left"
            | "right hand"
            | "left hand"
            | "main droite"
            | "main gauche"
            | "mano destra"
            | "mano sinistra"
            | "rechte hand"
            | "linke hand"
            | "md"
            | "mg"
            | "m d"
            | "m g"
            | "upper"
            | "lower"
            | "treble"
            | "bass"
            | "treble clef"
            | "bass clef"
            | "r"
            | "l"
    )
}

fn is_right_hand_label(name: &str) -> bool {
    let norm = normalize_text(name);
    matches!(
        norm.as_str(),
        "rh" | "r h" | "right" | "right hand" | "main droite" | "mano destra" | "rechte hand"
            | "md" | "m d" | "upper" | "treble" | "treble clef" | "r"
    )
}

fn is_left_hand_label(name: &str) -> bool {
    let norm = normalize_text(name);
    matches!(
        norm.as_str(),
        "lh" | "l h" | "left" | "left hand" | "main gauche" | "mano sinistra" | "linke hand"
            | "mg" | "m g" | "lower" | "bass" | "bass clef" | "l"
    )
}

fn is_second_piano_label(name: &str) -> bool {
    let norm = normalize_text(name);
    matches!(
        norm.as_str(),
        "piano 2" | "piano ii" | "pno 2" | "pno ii" | "pf 2" | "secondo" | "klavier 2"
            | "keyboard 2"
    )
}

fn is_numbered_piano_pair(a: &str, b: &str) -> bool {
    let na = normalize_text(a);
    let nb = normalize_text(b);
    let p1 = matches!(
        na.as_str(),
        "piano 1" | "piano i" | "pno 1" | "pno i" | "pf 1" | "primo" | "klavier 1" | "keyboard 1"
    );
    let p2 = matches!(
        nb.as_str(),
        "piano 2" | "piano ii" | "pno 2" | "pno ii" | "pf 2" | "secondo" | "klavier 2"
            | "keyboard 2"
    );
    let r1 = matches!(
        nb.as_str(),
        "piano 1" | "piano i" | "pno 1" | "pno i" | "pf 1" | "primo" | "klavier 1" | "keyboard 1"
    );
    let r2 = matches!(
        na.as_str(),
        "piano 2" | "piano ii" | "pno 2" | "pno ii" | "pf 2" | "secondo" | "klavier 2"
            | "keyboard 2"
    );
    (p1 && p2) || (r1 && r2)
}

/// Returns Ok(class) if all CSV `tracks` tokens match piano (or keyboard when allowed).
/// Otherwise returns the specific `FilterDropReason`.
pub fn classify_csv_tracks(tracks: &str, allow_keyboard: bool) -> Result<InstrumentClass, FilterDropReason> {
    let trimmed = tracks.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("na") {
        return Err(FilterDropReason::NonPianoProgram);
    }
    let parts: Vec<&str> = trimmed
        .split(['-', ',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(FilterDropReason::NonPianoProgram);
    }
    let mut saw_keyboard = false;
    for tok in parts {
        if let Ok(prog) = tok.parse::<u16>() {
            match classify_gm_program(prog) {
                InstrumentClass::Piano => {}
                InstrumentClass::Keyboard => {
                    if !allow_keyboard {
                        return Err(FilterDropReason::NonPianoProgram);
                    }
                    saw_keyboard = true;
                }
                InstrumentClass::NonPiano | InstrumentClass::Unknown => {
                    return Err(FilterDropReason::NonPianoProgram);
                }
            }
        } else {
            match classify_instrument_name(tok) {
                InstrumentClass::Piano => {}
                InstrumentClass::Keyboard => {
                    if !allow_keyboard {
                        return Err(FilterDropReason::NonPianoInstrumentName);
                    }
                    saw_keyboard = true;
                }
                InstrumentClass::NonPiano | InstrumentClass::Unknown => {
                    return Err(FilterDropReason::NonPianoInstrumentName);
                }
            }
        }
    }
    Ok(if saw_keyboard {
        InstrumentClass::Keyboard
    } else {
        InstrumentClass::Piano
    })
}

/// Backward-compatible helper: true iff `tracks` indicates solo piano (excluding harpsichord/clavinet/organ).
pub fn is_solo_piano_tracks(tracks: &str) -> bool {
    classify_csv_tracks(tracks, false).is_ok()
}

/// Always-rejected title phrases (multi-piano, 4-hands, ensembles, explicit X + piano duets).
const TITLE_ALWAYS_REJECT_PHRASES: &[&str] = &[
    "4 hands",
    "four hands",
    "4 hand",
    "four hand",
    "6 hands",
    "six hands",
    "2 pianos",
    "two pianos",
    "3 pianos",
    "three pianos",
    "4 pianos",
    "piano duet",
    "piano duo",
    "piano trio",
    "piano quartet",
    "piano quintet",
    "piano sextet",
    "string quartet",
    "string trio",
    "woodwind quintet",
    "brass quintet",
    "marching band",
    "concert band",
    "brass band",
    "jazz band",
    "big band",
    "full score",
    "orchestral score",
    "conductor score",
    "vocal score",
    "vocal part",
    "vocal solo",
    "for voice",
    "for vocal",
    "for vocals",
    "solo voice",
    "voice piano",
    "piano voice",
    "piano with vocal",
    "piano with voice",
    "vocal piano",
    "piano vocal",
    "satb",
    "ssaa",
    "ttbb",
    "barbershop",
    "lead sheet",
    "leadsheet",
    "1ra voz",
    "2da voz",
    "3ra voz",
    "3era voz",
    "primera voz",
    "segunda voz",
    "tercera voz",
    "voix i",
    "voix ii",
    "primo",
    "secondo",
    "for harp",
    "harp solo",
    "harp part",
    "harp version",
    "harp arr",
    "celtic harp",
    "pedal harp",
    "french horn",
    "english horn",
    "cor anglais",
    "waldhorn",
    "horn in f",
    "horn solo",
    "for horn",
    "horn part",
    "double bass",
    "electric bass",
    "bass guitar",
    "bass voice",
    "bass part",
    "bass solo",
    "bass clarinet",
    "bass trombone",
    "alto recorder",
    "alto sax",
    "alto saxophone",
    "alto part",
    "alto solo",
    "for alto",
    "tenor sax",
    "tenor saxophone",
    "tenor part",
    "tenor solo",
    "for tenor",
    "soprano sax",
    "soprano part",
    "soprano solo",
    "for soprano",
    "baritone sax",
    "baritone part",
    "baritone solo",
    "for baritone",
    "soprano bass",
    "tenor bass",
    "alto bass",
];

/// Instrument words that signify a non-piano piece when appearing in titles (unless overridden by
/// an explicit "for piano" / "piano arr" / "solo piano" marker).
const TITLE_INSTRUMENT_TOKENS: &[&str] = &[
    "flute",
    "flauto",
    "flöte",
    "flote",
    "piccolo",
    "recorder",
    "ocarina",
    "panpipe",
    "panpipes",
    "bagpipe",
    "bagpipes",
    "violin",
    "violino",
    "violine",
    "violon",
    "viola",
    "cello",
    "violoncello",
    "contrabass",
    "guitar",
    "guitare",
    "gitarre",
    "guitarra",
    "ukulele",
    "banjo",
    "mandolin",
    "lute",
    "sitar",
    "clarinet",
    "klarinette",
    "clarinetto",
    "oboe",
    "bassoon",
    "fagott",
    "fagotto",
    "sax",
    "saxophone",
    "saxophon",
    "trumpet",
    "trompete",
    "trompette",
    "trombone",
    "posaune",
    "tuba",
    "cornet",
    "flugelhorn",
    "euphonium",
    "sousaphone",
    "accordion",
    "akkordeon",
    "accordéon",
    "harmonica",
    "melodica",
    "concertina",
    "bandoneon",
    "drum",
    "drums",
    "drumset",
    "drumkit",
    "snare",
    "timpani",
    "marimba",
    "xylophone",
    "vibraphone",
    "glockenspiel",
    "percussion",
    "choir",
    "chorus",
    "soprano",
    "mezzo",
    "contralto",
    "tenor",
    "baritone",
];

/// Keyboard instrument keywords in titles (gated behind `--allow-keyboard`).
const TITLE_KEYBOARD_TOKENS: &[&str] = &[
    "harpsichord",
    "clavecin",
    "cembalo",
    "spinet",
    "virginal",
    "organ",
    "orgel",
    "orgue",
    "hammond",
    "harmonium",
    "celesta",
    "celeste",
    "clavinet",
    "clavichord",
];

/// Explicit solo-piano arrangement markers that excuse a single instrument word in the title
/// (e.g., "Cello Suite No. 6 Sarabande for Piano" or "Timmy Trumpet - Dumb (Piano Arr.)").
const SOLO_PIANO_OVERRIDE_PHRASES: &[&str] = &[
    "for piano",
    "piano solo",
    "solo piano",
    "piano arr",
    "arr for piano",
    "arranged for piano",
    "piano reduction",
    "piano transcription",
    "piano version",
    "piano cover",
    "easy piano",
    "piano sheet",
];

/// Check title/subtitle text for explicit non-piano, duet/4-hands, or keyboard keywords.
pub fn check_title_keywords(text: &str, allow_keyboard: bool) -> Result<(), FilterDropReason> {
    let lower = text.to_ascii_lowercase();
    let norm = normalize_text(text);
    if norm.is_empty() {
        return Ok(());
    }

    // 1. Always reject multi-piano, 4-hands, ensemble, and explicit X+piano patterns.
    for phrase in TITLE_ALWAYS_REJECT_PHRASES {
        if contains_phrase(&norm, phrase) {
            return Err(FilterDropReason::NonPianoTitleKeyword);
        }
    }
    // Check "<instr> +/and/&/with piano" or "piano +/and/&/with <instr>" explicitly.
    for connector in ["+", "&", " and ", " with "] {
        if lower.contains(connector) && lower.contains("piano") {
            let tokens: Vec<&str> = norm.split(' ').collect();
            let has_other_inst = tokens
                .iter()
                .any(|t| TITLE_INSTRUMENT_TOKENS.contains(t) || *t == "voice" || *t == "vocal" || *t == "harp" || *t == "horn" || *t == "alto" || *t == "bass");
            if has_other_inst {
                // Watch out for "(Drum and Bass) for Piano" where "and" is between Drum and Bass.
                let is_drum_and_bass =
                    contains_phrase(&norm, "drum and bass") && contains_phrase(&norm, "for piano");
                if !is_drum_and_bass {
                    return Err(FilterDropReason::NonPianoTitleKeyword);
                }
            }
        }
    }
    // Check trailing/parenthesized voice part tags like "(Alto)", "- Alto", "(Bass)", "- Bass", "(Voice)".
    for tag in ["(alto)", "(bass)", "(voice)", "(vocal)", "- alto", "- bass", ": alto", ": bass"] {
        if lower.contains(tag) {
            return Err(FilterDropReason::NonPianoTitleKeyword);
        }
    }

    // 2. Check explicit solo-piano arrangement marker.
    let has_solo_piano_override = SOLO_PIANO_OVERRIDE_PHRASES
        .iter()
        .any(|p| contains_phrase(&norm, p));

    let tokens: Vec<&str> = norm.split(' ').collect();

    // 3. Check keyboard keywords (Harpsichord / Organ / Celesta / Clavichord / Clavinet).
    if !allow_keyboard
        && !has_solo_piano_override
        && tokens.iter().any(|t| TITLE_KEYBOARD_TOKENS.contains(t))
    {
        return Err(FilterDropReason::NonPianoTitleKeyword);
    }

    // 4. Check other instrument keywords unless title explicitly states it's a solo piano arrangement.
    if !has_solo_piano_override && tokens.iter().any(|t| TITLE_INSTRUMENT_TOKENS.contains(t)) {
        return Err(FilterDropReason::NonPianoTitleKeyword);
    }

    Ok(())
}

/// High-confidence non-piano / lead-sheet / vocal tags in PDMX CSV `tags` column.
const NON_PIANO_TAG_SUBSTRINGS: &[&str] = &[
    "leadsheet",
    "lead-sheet",
    "choirpractice",
    "vocalpart",
    "celticcello",
    "jazztrumpet",
    "altosax",
    "tenorsax",
    "soloflute",
    "soloviolin",
    "solocello",
    "guitartab",
    "alto-sax",
    "saxophone",
    "trombone",
    "trumpet",
    "clarinet",
    "satb",
];

/// Check PDMX CSV `tags` for strong non-piano or lead-sheet signals (respecting solo-piano title overrides).
pub fn check_tags_keywords(tags: &str, title_text: &str) -> Result<(), FilterDropReason> {
    let tags_lower = tags.trim().to_ascii_lowercase();
    if tags_lower.is_empty() || tags_lower == "na" {
        return Ok(());
    }
    let title_norm = normalize_text(title_text);
    let has_solo_piano_override = SOLO_PIANO_OVERRIDE_PHRASES
        .iter()
        .any(|p| contains_phrase(&title_norm, p));
    if has_solo_piano_override {
        return Ok(());
    }
    // Check explicit tag tokens for exact matches (e.g. flute, violin, cello, choir).
    let tag_tokens: Vec<&str> = tags_lower
        .split(['-', ',', ';', '_', ' '])
        .filter(|s| !s.is_empty())
        .collect();
    if tag_tokens
        .iter()
        .any(|t| matches!(*t, "flute" | "violin" | "cello" | "choir" | "vocal" | "vocals" | "leadsheet" | "satb"))
    {
        return Err(FilterDropReason::NonPianoTitleKeyword);
    }
    for sub in NON_PIANO_TAG_SUBSTRINGS {
        if tags_lower.contains(sub) {
            return Err(FilterDropReason::NonPianoTitleKeyword);
        }
    }
    Ok(())
}

/// Inspect a MusicXML part's `<part-name>`, `<score-instrument><instrument-name>`, and `<midi-instrument>` fields.
fn inspect_part(part: &ScorePartInfo, allow_keyboard: bool) -> Result<InstrumentClass, FilterDropReason> {
    // 1. Check MIDI channel & program (1-based in MusicXML!).
    for &ch in &part.midi_channels {
        if ch == 10 {
            return Err(FilterDropReason::NonPianoProgram);
        }
    }
    let mut saw_keyboard = false;
    let mut saw_piano = false;
    for &prog in &part.midi_programs {
        if !(1..=128).contains(&prog) {
            return Err(FilterDropReason::NonPianoProgram);
        }
        match classify_gm_program(prog - 1) {
            InstrumentClass::Piano => saw_piano = true,
            InstrumentClass::Keyboard => {
                if !allow_keyboard {
                    return Err(FilterDropReason::NonPianoProgram);
                }
                saw_keyboard = true;
            }
            InstrumentClass::NonPiano | InstrumentClass::Unknown => {
                return Err(FilterDropReason::NonPianoProgram);
            }
        }
    }

    // 2. Check part-name & every instrument-name.
    let mut name_piano = false;
    let mut name_keyboard = false;
    let mut names: Vec<&str> = Vec::new();
    if let Some(ref pn) = part.part_name {
        names.push(pn.as_str());
    }
    for inm in &part.instrument_names {
        names.push(inm.as_str());
    }
    for name in names {
        match classify_instrument_name(name) {
            InstrumentClass::NonPiano => {
                return Err(FilterDropReason::NonPianoInstrumentName);
            }
            InstrumentClass::Keyboard => {
                if !allow_keyboard {
                    return Err(FilterDropReason::NonPianoInstrumentName);
                }
                name_keyboard = true;
            }
            InstrumentClass::Piano => name_piano = true,
            InstrumentClass::Unknown => {}
        }
    }

    // Prefer explicit name classification over default MIDI program 1 (= GM 0).
    if name_keyboard {
        Ok(InstrumentClass::Keyboard)
    } else if name_piano {
        Ok(InstrumentClass::Piano)
    } else if saw_keyboard {
        Ok(InstrumentClass::Keyboard)
    } else if saw_piano {
        // Note: MIDI program alone without a part/instrument name stays Unknown for 1-staff
        // disambiguation at the score level (ABC folk imports default to MIDI program 1).
        Ok(InstrumentClass::Unknown)
    } else {
        Ok(InstrumentClass::Unknown)
    }
}

/// Evaluate all MusicXML `<part-list>`, `<staves>`, and title evidence for solo piano.
pub fn classify_musicxml_score(
    meta: &ScoreMetadata,
    allow_keyboard: bool,
) -> Result<(), FilterDropReason> {
    if meta.parts.is_empty() {
        return Err(FilterDropReason::NoUsableLines);
    }
    let total_staves: usize = meta.parts.iter().map(|p| p.staves.max(1) as usize).sum();
    if meta.parts.len() > 2 || total_staves > 2 {
        return Err(FilterDropReason::TooManyParts);
    }

    // For 2-part, 2-staff scores, catch explicit 2-piano / 4-hands pairs as TooManyParts
    // before per-part name classification marks "Piano 2"/"Primo"/"Secondo" as NonPiano.
    if meta.parts.len() == 2 {
        let p0_name = meta.parts[0].part_name.as_deref().unwrap_or("");
        let p1_name = meta.parts[1].part_name.as_deref().unwrap_or("");
        let p0_inst = meta.parts[0]
            .instrument_names
            .first()
            .map(String::as_str)
            .unwrap_or("");
        let p1_inst = meta.parts[1]
            .instrument_names
            .first()
            .map(String::as_str)
            .unwrap_or("");
        if is_numbered_piano_pair(p0_name, p1_name)
            || is_numbered_piano_pair(p0_inst, p1_inst)
            || is_second_piano_label(p0_name)
            || is_second_piano_label(p1_name)
        {
            return Err(FilterDropReason::TooManyParts);
        }
    }

    // Inspect each part's MIDI programs/channels and part/instrument names.
    let mut classes = Vec::with_capacity(meta.parts.len());
    for part in &meta.parts {
        classes.push(inspect_part(part, allow_keyboard)?);
    }

    // Enforce part/stave shape + explicit piano evidence.
    match (meta.parts.len(), total_staves) {
        (1, 2) => {
            // Canonical grand-staff piano. Unnamed 2-staff scores are accepted unless flagged
            // by program/name/title checks above/below.
        }
        (1, 1) => {
            // Single-staff scores require explicit piano (or keyboard when allowed) name evidence.
            // This filters out the large pool of unnamed ABC folk/fiddle tunes whose default
            // MIDI program is 0 (Acoustic Grand Piano).
            if !matches!(
                classes[0],
                InstrumentClass::Piano | InstrumentClass::Keyboard
            ) {
                return Err(FilterDropReason::NonPianoInstrumentName);
            }
        }
        (2, 2) => {
            let p0_name = meta.parts[0].part_name.as_deref().unwrap_or("");
            let p1_name = meta.parts[1].part_name.as_deref().unwrap_or("");
            let p0_inst = meta.parts[0]
                .instrument_names
                .first()
                .map(String::as_str)
                .unwrap_or("");
            let p1_inst = meta.parts[1]
                .instrument_names
                .first()
                .map(String::as_str)
                .unwrap_or("");

            // Reject 2-piano / 4-hands pairs ("Piano 1" + "Piano 2", "Primo" + "Secondo").
            if is_numbered_piano_pair(p0_name, p1_name)
                || is_numbered_piano_pair(p0_inst, p1_inst)
                || is_second_piano_label(p0_name)
                || is_second_piano_label(p1_name)
            {
                return Err(FilterDropReason::TooManyParts);
            }

            // Require either both parts explicitly piano/keyboard OR a left/right hand pair.
            let both_piano_or_kb = matches!(
                classes[0],
                InstrumentClass::Piano | InstrumentClass::Keyboard
            ) && matches!(
                classes[1],
                InstrumentClass::Piano | InstrumentClass::Keyboard
            );
            let hand_pair = (is_right_hand_label(p0_name) && is_left_hand_label(p1_name))
                || (is_left_hand_label(p0_name) && is_right_hand_label(p1_name))
                || (is_right_hand_label(p0_inst) && is_left_hand_label(p1_inst))
                || (is_left_hand_label(p0_inst) && is_right_hand_label(p1_inst));
            let one_piano_one_hand = (matches!(
                classes[0],
                InstrumentClass::Piano | InstrumentClass::Keyboard
            ) && (is_hand_label(p1_name) || is_hand_label(p1_inst)))
                || (matches!(
                    classes[1],
                    InstrumentClass::Piano | InstrumentClass::Keyboard
                ) && (is_hand_label(p0_name) || is_hand_label(p0_inst)));

            // Reject "Bass" standalone paired with something non-hand/non-piano.
            if !(both_piano_or_kb || hand_pair || one_piano_one_hand) {
                return Err(FilterDropReason::NonPianoInstrumentName);
            }
        }
        _ => return Err(FilterDropReason::TooManyParts),
    }

    // Also check MusicXML work/movement titles for instrument/4-hands keywords.
    if let Some(ref wt) = meta.work_title {
        check_title_keywords(wt, allow_keyboard)?;
    }
    if let Some(ref mt) = meta.movement_title {
        check_title_keywords(mt, allow_keyboard)?;
    }

    Ok(())
}

/// Minimal RFC 4180 CSV record reader over a `BufRead`.
/// Handles UTF-8 BOM (stripped by caller), quoted fields, escaped `""`, `\r\n`/`\n`,
/// and embedded newlines inside quoted fields.
fn read_csv_record<R: BufRead>(
    reader: &mut R,
    buf: &mut String,
) -> std::io::Result<Option<Vec<String>>> {
    let mut record = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut started = false;

    loop {
        buf.clear();
        let n = reader.read_line(buf)?;
        if n == 0 {
            if !started && !in_quotes {
                return Ok(None);
            }
            record.push(field);
            return Ok(Some(record));
        }
        started = true;
        let line = buf.as_str();
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if in_quotes {
                if c == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                } else {
                    field.push(c);
                }
            } else {
                match c {
                    ',' => {
                        record.push(std::mem::take(&mut field));
                    }
                    '"' if field.is_empty() => {
                        in_quotes = true;
                    }
                    '\r' | '\n' => {}
                    _ => {
                        field.push(c);
                    }
                }
            }
        }
        if !in_quotes {
            if record.is_empty()
                && field.is_empty()
                && line.trim_end_matches(['\r', '\n']).is_empty()
            {
                started = false;
                continue;
            }
            record.push(field);
            return Ok(Some(record));
        }
    }
}

fn is_true(val: &str) -> bool {
    matches!(val.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes")
}

fn non_na(val: &str) -> Option<String> {
    let t = val.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("na") {
        None
    } else {
        Some(t.to_string())
    }
}

/// Parse dash/comma/semicolon-separated genres into lowercase deduplicated strings.
pub fn parse_genres(raw: &str) -> Vec<String> {
    let Some(val) = non_na(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for tok in val.split(['-', ',', ';']) {
        let g = tok.trim().to_ascii_lowercase();
        if !g.is_empty() && g != "na" && !out.contains(&g) {
            out.push(g);
        }
    }
    out
}

/// Normalize a PDMX `mxl` CSV path like `./mxl/1/11/Qm....mxl` into a relative path
/// under the `mxl/` root (e.g. `1/11/Qm....mxl`).
fn normalize_mxl_rel(raw: &str) -> Option<PathBuf> {
    let s = raw.trim().replace('\\', "/");
    let s = s.strip_prefix("./").unwrap_or(&s);
    let s = s.strip_prefix("mxl/").unwrap_or(s);
    let s = s.trim_start_matches('/');
    if s.is_empty() || s.eq_ignore_ascii_case("na") {
        return None;
    }
    // Guard against path traversal in untrusted CSV input.
    let mut rel = PathBuf::new();
    for comp in Path::new(s).components() {
        match comp {
            std::path::Component::Normal(c) => rel.push(c),
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    (!rel.as_os_str().is_empty()).then_some(rel)
}

fn resolve_mxl_source(mxl_root: &Path, rel: &Path) -> Option<PathBuf> {
    let direct = mxl_root.join(rel);
    if direct.is_file() {
        return Some(direct);
    }
    let nested = mxl_root.join("mxl").join(rel);
    if nested.is_file() {
        return Some(nested);
    }
    None
}

fn link_or_copy(src: &Path, dst: &Path) -> std::io::Result<bool> {
    if let Ok(meta) = fs::metadata(dst)
        && let Ok(src_meta) = fs::metadata(src)
        && meta.len() == src_meta.len()
    {
        return Ok(true);
    }
    let _ = fs::remove_file(dst);
    match fs::hard_link(src, dst) {
        Ok(()) => Ok(true),
        Err(_) => {
            fs::copy(src, dst)?;
            Ok(false)
        }
    }
}

struct Candidate {
    rel: PathBuf,
    src: PathBuf,
    title: Option<String>,
    composer: Option<String>,
    genres: Vec<String>,
    n_notes: usize,
    n_lyrics: usize,
    /// Normalized title words (score title and PDMX song name) for duplicate detection.
    title_keys: Vec<Vec<String>>,
    /// (favorites, views): the most popular arrangement of a song is the one kept.
    popularity: (u64, u64),
}

/// A candidate that passed validation, with its melody fingerprint.
struct Accepted {
    cand: Candidate,
    grams: Vec<u32>,
}

/// Interval n-gram length used for melody fingerprints.
const DEDUP_GRAM: usize = 8;
/// Fingerprint grams shared by more scores than this are too common to identify a song.
const DEDUP_MAX_DF: u32 = 64;
/// Minimum shared grams before two scores can be called the same song.
const DEDUP_MIN_SHARED: usize = 12;
/// Scores with unrelated titles must share this many grams, and two thirds of the larger
/// fingerprint, to be merged (hymn texts sung to a shared tune stay separate).
const DEDUP_MIN_SHARED_UNTITLED: usize = 30;

fn validate_candidate(
    cand: &Candidate,
    opts: &PdmxImportOptions,
) -> Result<Vec<u32>, FilterDropReason> {
    let bytes = fs::read(&cand.src).map_err(|_| FilterDropReason::ParseFailure)?;
    let xml = read_mxl(&bytes).map_err(|_| FilterDropReason::ParseFailure)?;
    let (score, meta) =
        parse_musicxml_with_parts(&xml).map_err(|_| FilterDropReason::ParseFailure)?;
    if !opts.all_instruments {
        classify_musicxml_score(&meta, opts.allow_keyboard)?;
        // Reject 1-staff scores where >=50% of notes carry lyrics (vocal melody / lead sheet lines).
        if meta.parts.len() == 1
            && meta.parts[0].staves.max(1) == 1
            && cand.n_lyrics >= 4
            && cand.n_lyrics.saturating_mul(2) >= cand.n_notes.max(1)
        {
            return Err(FilterDropReason::NonPianoInstrumentName);
        }
    }
    let lines = split_lines(&score);
    if lines.is_empty() {
        return Err(FilterDropReason::NoUsableLines);
    }
    Ok(melody_fingerprint(&lines))
}

/// Hashed interval n-grams of a score's melody lines (the top line and whole-score/cross-staff
/// skylines). Interval-based, so arrangements in other keys or octaves still match.
fn melody_fingerprint(lines: &[crate::model::Line]) -> Vec<u32> {
    let mut grams: Vec<u32> = lines
        .iter()
        .filter(|l| l.is_top || (l.kind == crate::model::LineKind::Skyline && l.staff.is_none()))
        .flat_map(|l| {
            l.ivals.windows(DEDUP_GRAM).map(|w| {
                // FNV-1a over the interval bytes.
                let mut h: u32 = 0x811c_9dc5;
                for &i in w {
                    h ^= i as u8 as u32;
                    h = h.wrapping_mul(0x0100_0193);
                }
                h
            })
        })
        .collect();
    grams.sort_unstable();
    grams.dedup();
    grams
}

/// Words that say how a score is arranged rather than what song it is.
const TITLE_STOP_WORDS: &[&str] = &[
    "a", "an", "the", "for", "and", "arr", "arranged", "arrangement", "by", "of", "from", "in",
    "version", "easy", "simple", "simplified", "beginner", "beginners", "intermediate", "advanced",
    "level", "solo", "duet", "duo", "trio", "quartet", "quintet", "ensemble", "orchestra", "band",
    "sheet", "music", "score", "full", "cover", "ost", "theme", "transcription", "transcribed",
    "with", "accompaniment", "part", "parts", "satb", "ssa", "ttbb", "edition", "short", "long",
    "my", "new", "original", "official", "mp3", "midi", "musescore", "na",
];

/// Normalized title words with arrangement words and instrument names removed.
fn title_key(s: &str) -> Vec<String> {
    let mut ws: Vec<String> = s
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .filter(|w| !TITLE_STOP_WORDS.contains(w))
        .filter(|w| super::instruments::family_from_name(w).is_none())
        .map(str::to_string)
        .collect();
    ws.sort();
    ws.dedup();
    ws
}

/// Two titles name the same song if most words of the shorter one appear in the longer one.
fn titles_match(a: &[Vec<String>], b: &[Vec<String>]) -> bool {
    a.iter().any(|x| {
        b.iter().any(|y| {
            if x.is_empty() || y.is_empty() {
                return false;
            }
            let shared = x.iter().filter(|w| y.binary_search(w).is_ok()).count();
            shared * 5 >= x.len().min(y.len()) * 3
        })
    })
}

/// One kept/dropped pair from content deduplication.
struct DedupPair {
    kept: usize,
    dropped: usize,
    shared: usize,
    titles: bool,
}

/// Keep one arrangement per song. Scores are visited from most to least popular; a score is
/// dropped when its melody fingerprint overlaps a kept score's: half of the smaller fingerprint
/// (and a quarter of the larger, so one movement doesn't swallow a whole suite) if the titles
/// match, or two thirds of the larger one (near-identical content) if they don't.
/// Comparing only against kept scores avoids chaining A~B~C into one group.
fn dedup_songs(acc: &[Accepted]) -> (Vec<bool>, Vec<DedupPair>) {
    let mut df: rustc_hash::FxHashMap<u32, u32> = rustc_hash::FxHashMap::default();
    for a in acc {
        for &g in &a.grams {
            *df.entry(g).or_insert(0) += 1;
        }
    }
    let eff: Vec<Vec<u32>> = acc
        .par_iter()
        .map(|a| {
            a.grams
                .iter()
                .copied()
                .filter(|g| df.get(g).is_some_and(|&d| d <= DEDUP_MAX_DF))
                .collect()
        })
        .collect();
    let mut order: Vec<usize> = (0..acc.len()).collect();
    order.sort_by(|&a, &b| {
        acc[b]
            .cand
            .popularity
            .cmp(&acc[a].cand.popularity)
            .then(a.cmp(&b))
    });

    let mut keep = vec![false; acc.len()];
    let mut pairs = Vec::new();
    let mut postings: rustc_hash::FxHashMap<u32, Vec<u32>> = rustc_hash::FxHashMap::default();
    let mut shared: rustc_hash::FxHashMap<u32, usize> = rustc_hash::FxHashMap::default();
    for &i in &order {
        shared.clear();
        for g in &eff[i] {
            if let Some(ps) = postings.get(g) {
                for &j in ps {
                    *shared.entry(j).or_insert(0) += 1;
                }
            }
        }
        let mut best: Option<(usize, usize, bool)> = None;
        for (&j, &n) in &shared {
            let j = j as usize;
            if n < DEDUP_MIN_SHARED {
                continue;
            }
            let (a, b) = (eff[i].len(), eff[j].len());
            let titles = titles_match(&acc[i].cand.title_keys, &acc[j].cand.title_keys);
            let dup = (titles && n * 2 >= a.min(b) && n * 4 >= a.max(b))
                || (n >= DEDUP_MIN_SHARED_UNTITLED && n * 3 >= a.max(b) * 2);
            if dup && best.is_none_or(|(_, bn, _)| n > bn) {
                best = Some((j, n, titles));
            }
        }
        if let Some((j, n, titles)) = best {
            pairs.push(DedupPair {
                kept: j,
                dropped: i,
                shared: n,
                titles,
            });
            continue;
        }
        keep[i] = true;
        for &g in &eff[i] {
            postings.entry(g).or_default().push(i as u32);
        }
    }
    (keep, pairs)
}

fn write_dedup_report(out: &Path, acc: &[Accepted], pairs: &[DedupPair]) -> std::io::Result<()> {
    let mut w = BufWriter::new(File::create(out.join("dedup-report.tsv"))?);
    writeln!(w, "kept_title\tdropped_title\tshared\ttitles_match\tkept_path\tdropped_path")?;
    let clean = |s: &Option<String>| {
        s.as_deref()
            .unwrap_or("")
            .replace(['\t', '\n', '\r'], " ")
    };
    for p in pairs {
        let (k, d) = (&acc[p.kept].cand, &acc[p.dropped].cand);
        writeln!(
            w,
            "{}\t{}\t{}\t{}\t{}\t{}",
            clean(&k.title),
            clean(&d.title),
            p.shared,
            p.titles,
            k.rel.display(),
            d.rel.display()
        )?;
    }
    w.flush()
}

fn record_drop(stats: &mut PdmxImportStats, reason: FilterDropReason) {
    match reason {
        FilterDropReason::TooManyParts => stats.dropped_too_many_parts += 1,
        FilterDropReason::NonPianoProgram => stats.dropped_non_piano_program += 1,
        FilterDropReason::NonPianoInstrumentName => stats.dropped_non_piano_instrument_name += 1,
        FilterDropReason::NonPianoTitleKeyword => stats.dropped_non_piano_title_keyword += 1,
        FilterDropReason::ParseFailure => stats.dropped_parse_failure += 1,
        FilterDropReason::NoUsableLines => stats.dropped_no_usable_lines += 1,
    }
}

/// Filter `PDMX.csv` and materialize the selected `.mxl` files and `.meta.json` sidecars.
///
/// Keeps license-safe rows from PDMX's deduplicated subset, then (unless `all_instruments`)
/// only solo piano, then removes remaining arrangements of the same song (see [`dedup_songs`]).
pub fn import_pdmx(opts: &PdmxImportOptions) -> anyhow::Result<PdmxImportStats> {
    let file = File::open(&opts.csv)
        .map_err(|e| anyhow::anyhow!("cannot open CSV {}: {e}", opts.csv.display()))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut line_buf = String::with_capacity(4096);

    let Some(mut header) = read_csv_record(&mut reader, &mut line_buf)? else {
        anyhow::bail!("CSV {} is empty", opts.csv.display());
    };
    if let Some(first) = header.first_mut()
        && let Some(stripped) = first.strip_prefix('\u{FEFF}')
    {
        *first = stripped.to_string();
    }
    let cols: HashMap<String, usize> = header
        .into_iter()
        .enumerate()
        .map(|(i, name)| (name.trim().to_string(), i))
        .collect();

    let need = |name: &str| -> anyhow::Result<usize> {
        cols.get(name)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing required CSV column '{name}'"))
    };
    let i_mxl = need("mxl")?;
    let i_no_lic = need("subset:no_license_conflict")?;
    let i_dedup = need("subset:deduplicated")?;
    let i_n_tracks = need("n_tracks")?;
    let i_tracks = need("tracks")?;
    let i_title = cols.get("title").copied();
    let i_subtitle = cols.get("subtitle").copied();
    let i_song_name = cols.get("song_name").copied();
    let i_composer = cols.get("composer_name").copied();
    let i_artist = cols.get("artist_name").copied();
    let i_genres = cols.get("genres").copied();
    let i_tags = cols.get("tags").copied();
    let i_n_notes = cols.get("n_notes").copied();
    let i_n_lyrics = cols.get("n_lyrics").copied();
    let i_favorites = cols.get("n_favorites").copied();
    let i_views = cols.get("n_views").copied();

    fn get(row: &[String], idx: Option<usize>) -> &str {
        idx.and_then(|i| row.get(i))
            .map(String::as_str)
            .unwrap_or("")
    }
    fn count(row: &[String], idx: Option<usize>) -> u64 {
        let s = get(row, idx).trim();
        s.parse::<u64>()
            .ok()
            .or_else(|| s.parse::<f64>().ok().map(|f| f.max(0.0) as u64))
            .unwrap_or(0)
    }

    fs::create_dir_all(&opts.out)?;
    let mut stats = PdmxImportStats::default();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut accepted: Vec<Accepted> = Vec::new();
    let batch_size = 1024usize;
    let mut eof = false;

    while !eof {
        if let Some(limit) = opts.limit
            && accepted.len() >= limit
        {
            stats.hit_limit = true;
            break;
        }

        // Fill a batch of CSV-eligible candidates while counting CSV-level drops in order.
        candidates.clear();
        while candidates.len() < batch_size {
            let Some(row) = read_csv_record(&mut reader, &mut line_buf)? else {
                eof = true;
                break;
            };
            stats.rows_seen += 1;

            if !is_true(get(&row, Some(i_no_lic))) {
                stats.dropped_license_conflict += 1;
                continue;
            }
            if !is_true(get(&row, Some(i_dedup))) {
                stats.dropped_duplicate += 1;
                continue;
            }
            let title_text = [
                non_na(get(&row, i_title)),
                non_na(get(&row, i_subtitle)),
                non_na(get(&row, i_song_name)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
            if !opts.all_instruments {
                let n_tracks = get(&row, Some(i_n_tracks)).trim().parse::<u32>().ok();
                if !matches!(n_tracks, Some(1 | 2)) {
                    stats.dropped_too_many_parts += 1;
                    continue;
                }
                if let Err(reason) =
                    classify_csv_tracks(get(&row, Some(i_tracks)), opts.allow_keyboard)
                {
                    record_drop(&mut stats, reason);
                    continue;
                }
                if !title_text.is_empty()
                    && let Err(reason) = check_title_keywords(&title_text, opts.allow_keyboard)
                {
                    record_drop(&mut stats, reason);
                    continue;
                }
                if let Err(reason) = check_tags_keywords(get(&row, i_tags), &title_text) {
                    record_drop(&mut stats, reason);
                    continue;
                }
            }
            let Some(rel) = normalize_mxl_rel(get(&row, Some(i_mxl))) else {
                stats.dropped_missing_mxl_path += 1;
                continue;
            };
            let Some(src) = resolve_mxl_source(&opts.mxl_root, &rel) else {
                stats.dropped_missing_mxl_file += 1;
                continue;
            };

            let title = non_na(get(&row, i_title)).or_else(|| non_na(get(&row, i_song_name)));
            let composer = non_na(get(&row, i_composer)).or_else(|| non_na(get(&row, i_artist)));
            let genres = parse_genres(get(&row, i_genres));
            let n_notes = get(&row, i_n_notes).trim().parse::<usize>().unwrap_or(0);
            let n_lyrics = get(&row, i_n_lyrics).trim().parse::<usize>().unwrap_or(0);
            let title_keys = [non_na(get(&row, i_title)), non_na(get(&row, i_song_name))]
                .into_iter()
                .flatten()
                .map(|t| title_key(&t))
                .filter(|k| !k.is_empty())
                .collect();
            candidates.push(Candidate {
                rel,
                src,
                title,
                composer,
                genres,
                n_notes,
                n_lyrics,
                title_keys,
                popularity: (count(&row, i_favorites), count(&row, i_views)),
            });
        }

        if candidates.is_empty() {
            continue;
        }

        // Parse and validate the .mxl files in parallel.
        let verdicts: Vec<Result<Vec<u32>, FilterDropReason>> = candidates
            .par_iter()
            .map(|c| validate_candidate(c, opts))
            .collect();

        for (cand, verdict) in candidates.drain(..).zip(verdicts) {
            if let Some(limit) = opts.limit
                && accepted.len() >= limit
            {
                stats.hit_limit = true;
                break;
            }
            match verdict {
                Ok(grams) => accepted.push(Accepted { cand, grams }),
                Err(reason) => record_drop(&mut stats, reason),
            }
        }
    }

    // One arrangement per song.
    let keep = if opts.content_dedup {
        let (keep, pairs) = dedup_songs(&accepted);
        stats.dropped_same_song = pairs.len();
        write_dedup_report(&opts.out, &accepted, &pairs)?;
        keep
    } else {
        vec![true; accepted.len()]
    };

    for (a, keep) in accepted.into_iter().zip(keep) {
        if !keep {
            continue;
        }
        let cand = a.cand;
        let dst = opts.out.join(&cand.rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        match link_or_copy(&cand.src, &dst) {
            Ok(true) => stats.hard_linked += 1,
            Ok(false) => stats.copied += 1,
            Err(e) => {
                tracing::warn!(
                    "failed to link/copy {} -> {}: {e}",
                    cand.src.display(),
                    dst.display()
                );
                stats.dropped_copy_error += 1;
                continue;
            }
        }

        let meta = SidecarMeta {
            title: cand.title,
            composer: cand.composer,
            genres: cand.genres,
        };
        let stem = dst
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sidecar = dst.with_file_name(format!("{stem}.meta.json"));
        let mut w = BufWriter::new(File::create(&sidecar)?);
        serde_json::to_writer(&mut w, &meta)?;
        w.flush()?;

        stats.rows_kept += 1;
    }

    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn make_mxl_bytes(xml: &str) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("META-INF/container.xml", opts).unwrap();
        w.write_all(
            br#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="score.xml"/></rootfiles></container>"#,
        )
        .unwrap();
        w.start_file("score.xml", opts).unwrap();
        w.write_all(xml.as_bytes()).unwrap();
        w.finish().unwrap().into_inner()
    }

    fn make_musicxml(part_list: &str, parts: &str, title: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="3.1">
  <work><work-title>{title}</work-title></work>
  <part-list>{part_list}</part-list>
  {parts}
</score-partwise>"#
        )
    }

    fn four_notes(staves: u8) -> String {
        let staves_xml = if staves > 1 {
            format!("<staves>{staves}</staves>")
        } else {
            String::new()
        };
        format!(
            r#"<measure number="1">
  <attributes><divisions>1</divisions>{staves_xml}</attributes>
  <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
  <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
  <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
  <note><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
</measure>"#
        )
    }

    #[test]
    fn csv_handles_quotes_escapes_and_newlines() {
        let data = "a,b,c\r\n1,\"hello, \"\"world\"\"\",\"line1\nline2\"\r\n3,NA,4\n";
        let mut r = BufReader::new(Cursor::new(data.as_bytes()));
        let mut buf = String::new();
        assert_eq!(
            read_csv_record(&mut r, &mut buf).unwrap().unwrap(),
            vec!["a", "b", "c"]
        );
        assert_eq!(
            read_csv_record(&mut r, &mut buf).unwrap().unwrap(),
            vec!["1", "hello, \"world\"", "line1\nline2"]
        );
        assert_eq!(
            read_csv_record(&mut r, &mut buf).unwrap().unwrap(),
            vec!["3", "NA", "4"]
        );
        assert!(read_csv_record(&mut r, &mut buf).unwrap().is_none());
    }

    #[test]
    fn gm_program_and_track_classification() {
        // Piano programs (0..=5)
        for p in ["0", "0-0", "1", "2", "3", "4", "5", "0-5"] {
            assert!(is_solo_piano_tracks(p), "expected piano for {p}");
        }
        // Keyboard programs (6, 7, 8, 16..=20) gated behind allow_keyboard
        for p in ["6", "7", "8", "16", "19", "20"] {
            assert!(!is_solo_piano_tracks(p), "expected rejected by default for {p}");
            assert_eq!(
                classify_csv_tracks(p, true),
                Ok(InstrumentClass::Keyboard),
                "expected keyboard allowed for {p}"
            );
        }
        // Non-piano
        for p in ["0-40", "0-91", "24", "40", "73", "NA", ""] {
            assert!(!is_solo_piano_tracks(p), "expected non-piano for {p}");
            assert!(classify_csv_tracks(p, true).is_err());
        }
        assert!(is_solo_piano_tracks("Acoustic Grand Piano"));
        assert!(is_solo_piano_tracks("Klavier"));
        assert!(is_solo_piano_tracks("Electric Piano"));
        assert!(is_solo_piano_tracks("Keyboard"));
        assert!(!is_solo_piano_tracks("Harpsichord"));
        assert_eq!(
            classify_csv_tracks("Harpsichord", true),
            Ok(InstrumentClass::Keyboard)
        );
        assert_eq!(
            parse_genres("Classical-Soundtrack-classical"),
            vec!["classical", "soundtrack"]
        );
        assert_eq!(parse_genres("NA"), Vec::<String>::new());
    }

    #[test]
    fn instrument_name_classifier_variants() {
        for pos in [
            "Piano",
            "Grand Piano",
            "Klavier",
            "Opretstående klaver",
            "Pianoforte",
            "Acoustic Piano",
            "Acoustic Grand Piano",
            "Bright Piano",
            "Electric Piano",
            "Piano, Wide Suitcase",
            "Keyboard",
        ] {
            assert_eq!(
                classify_instrument_name(pos),
                InstrumentClass::Piano,
                "expected Piano for '{pos}'"
            );
        }
        for kb in [
            "Harpsichord",
            "Cembalo",
            "Pipe Organ",
            "Church Organ",
            "Organ",
            "Celesta",
            "Clavichord",
            "Clavinet",
        ] {
            assert_eq!(
                classify_instrument_name(kb),
                InstrumentClass::Keyboard,
                "expected Keyboard for '{kb}'"
            );
        }
        for neg in [
            "Flute",
            "Grade 7 Flute",
            "Violin",
            "Cello",
            "Classical Guitar",
            "Voice",
            "Voice + Piano",
            "Piano and Violin",
            "Tenor I/II",
            "Bass I/II",
            "Tenor\nLead",
            "Drumset",
            "Snare Line",
            "Flauto di Pan",
            "Clarinet",
            "Alto Sax",
            "Trumpet",
            "Accordion",
            "Harp",
            "Primo",
            "Secondo",
            "Piano 2",
        ] {
            assert_eq!(
                classify_instrument_name(neg),
                InstrumentClass::NonPiano,
                "expected NonPiano for '{neg}'"
            );
        }
    }

    #[test]
    fn title_keyword_filter_cases() {
        // Positive piano titles
        assert!(check_title_keywords("Moonlight Sonata Op. 27 No. 2", false).is_ok());
        assert!(check_title_keywords("Cello Suite No. 6 Sarabande for Piano", false).is_ok());
        assert!(check_title_keywords("Hark the voice of Jesus crying", false).is_ok());
        assert!(check_title_keywords("Timmy Trumpet - Dumb (Piano Arr.)", false).is_ok());
        assert!(check_title_keywords("Jumpup (Drum and Bass) for Piano", false).is_ok());

        // Negative titles
        assert_eq!(
            check_title_keywords("Minor Scales and Arpeggios - Grade 7 Flute", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert_eq!(
            check_title_keywords("Sonata for Voice + Piano", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert_eq!(
            check_title_keywords("Lied for Voice and Piano", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert_eq!(
            check_title_keywords("Symphony No. 5 (Piano 4 Hands)", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert_eq!(
            check_title_keywords("Sonatine for Piano Four Hands", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert_eq!(
            check_title_keywords("Sonata for 2 Pianos K.448", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert_eq!(
            check_title_keywords("Gavotte (Piano Duet)", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert_eq!(
            check_title_keywords("Theme from Schindler's List Solo Cello", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert_eq!(
            check_title_keywords("Beethoven Piano Concerto No. 5 (4 hands: Secondo)", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );

        // Keyboard gated behind allow_keyboard
        assert_eq!(
            check_title_keywords("Sonata for Harpsichord", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert!(check_title_keywords("Sonata for Harpsichord", true).is_ok());
        assert_eq!(
            check_title_keywords("Fugue for Organ", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert!(check_title_keywords("Fugue for Organ", true).is_ok());

        // Spanish/vocal harmony parts and tags
        assert_eq!(
            check_title_keywords("HA NACIDO EL REDENTOR 2DA VOZ", false),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert_eq!(
            check_tags_keywords("leadsheet-anthem-german", "Das Deutschlandlied"),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert_eq!(
            check_tags_keywords("flute-scales-riam-grade", "Minor Scales"),
            Err(FilterDropReason::NonPianoTitleKeyword)
        );
        assert!(
            check_tags_keywords(
                "arrange-hardstyle-timmytrumpet-edm",
                "Timmy Trumpet - Dumb (Piano Arr.)"
            )
            .is_ok()
        );
        assert!(check_tags_keywords("bach-choralvorspiel", "Nun komm der Heiden Heiland").is_ok());
    }

    #[test]
    fn musicxml_shape_and_part_classification() {
        let p = |id: &str, pn: Option<&str>, inm: &[&str], progs: &[u16], staves: u8| ScorePartInfo {
            id: id.into(),
            part_name: pn.map(Into::into),
            part_abbreviation: None,
            instrument_names: inm.iter().map(|s| (*s).into()).collect(),
            midi_programs: progs.to_vec(),
            midi_channels: vec![],
            staves,
        };

        // 1 part, 2 staves Piano -> OK
        let grand = ScoreMetadata {
            parts: vec![p("P1", Some("Grand Piano"), &["Piano"], &[1], 2)],
            ..Default::default()
        };
        assert_eq!(classify_musicxml_score(&grand, false), Ok(()));

        // 1 part, 1 staff named Piano -> OK (simple piece)
        let simple = ScoreMetadata {
            parts: vec![p("P1", Some("Piano"), &["Piano"], &[1], 1)],
            ..Default::default()
        };
        assert_eq!(classify_musicxml_score(&simple, false), Ok(()));

        // 1 part, 1 staff unnamed (ABC folk tune with default MIDI program 1) -> REJECT
        let unnamed = ScoreMetadata {
            parts: vec![p("P1", None, &[], &[1], 1)],
            ..Default::default()
        };
        assert_eq!(
            classify_musicxml_score(&unnamed, false),
            Err(FilterDropReason::NonPianoInstrumentName)
        );

        // 2 parts, 1 staff each: rh + lh -> OK
        let rh_lh = ScoreMetadata {
            parts: vec![
                p("P1", Some("rh"), &["rh"], &[1], 1),
                p("P2", Some("lh"), &["lh"], &[1], 1),
            ],
            ..Default::default()
        };
        assert_eq!(classify_musicxml_score(&rh_lh, false), Ok(()));

        // 2 parts, 1 staff each: Tenor I/II + Bass I/II with Grand Piano sound -> REJECT
        let choir = ScoreMetadata {
            parts: vec![
                p("P1", Some("Tenor I/II"), &["Grand Piano"], &[1], 1),
                p("P2", Some("Bass I/II"), &["Grand Piano"], &[1], 1),
            ],
            ..Default::default()
        };
        assert_eq!(
            classify_musicxml_score(&choir, false),
            Err(FilterDropReason::NonPianoInstrumentName)
        );

        // 2 parts, 2 staves each (Piano 4 hands / 2 pianos) -> TooManyParts
        let four_hands = ScoreMetadata {
            parts: vec![
                p("P1", Some("Piano"), &["Piano"], &[1], 2),
                p("P2", Some("Piano"), &["Piano"], &[1], 2),
            ],
            ..Default::default()
        };
        assert_eq!(
            classify_musicxml_score(&four_hands, false),
            Err(FilterDropReason::TooManyParts)
        );

        // 2 parts, 1 staff each: Piano 1 + Piano 2 -> TooManyParts
        let two_pianos = ScoreMetadata {
            parts: vec![
                p("P1", Some("Piano 1"), &["Piano"], &[1], 1),
                p("P2", Some("Piano 2"), &["Piano"], &[1], 1),
            ],
            ..Default::default()
        };
        assert_eq!(
            classify_musicxml_score(&two_pianos, false),
            Err(FilterDropReason::TooManyParts)
        );

        // Voice + Piano (1 staff + 2 staves) -> TooManyParts
        let voice_piano = ScoreMetadata {
            parts: vec![
                p("P1", Some("Voice"), &["Voice"], &[53], 1),
                p("P2", Some("Piano"), &["Piano"], &[1], 2),
            ],
            ..Default::default()
        };
        assert_eq!(
            classify_musicxml_score(&voice_piano, false),
            Err(FilterDropReason::TooManyParts)
        );

        // Harpsichord (MusicXML midi-program 7 -> GM 6) gated by allow_keyboard
        let harpsichord = ScoreMetadata {
            parts: vec![p("P1", Some("Harpsichord"), &["Harpsichord"], &[7], 2)],
            ..Default::default()
        };
        assert_eq!(
            classify_musicxml_score(&harpsichord, false),
            Err(FilterDropReason::NonPianoProgram)
        );
        assert_eq!(classify_musicxml_score(&harpsichord, true), Ok(()));
    }

    #[test]
    fn normalizes_and_rejects_traversal_paths() {
        assert_eq!(
            normalize_mxl_rel("./mxl/1/11/abc.mxl"),
            Some(PathBuf::from("1").join("11").join("abc.mxl"))
        );
        assert_eq!(normalize_mxl_rel("../etc/passwd"), None);
        assert_eq!(normalize_mxl_rel("NA"), None);
    }

    #[test]
    fn end_to_end_import_filters_and_writes_sidecars() {
        let tmp = std::env::temp_dir().join(format!("musisearch-pdmx-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let mxl_root = tmp.join("mxl");
        let sub = mxl_root.join("1").join("11");
        fs::create_dir_all(&sub).unwrap();

        let piano_grand = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Grand Piano</part-name><score-instrument id="P1-I1"><instrument-name>Piano</instrument-name></score-instrument><midi-instrument id="P1-I1"><midi-program>1</midi-program></midi-instrument></score-part>"#,
            &format!(r#"<part id="P1">{}</part>"#, four_notes(2)),
            "Prelude",
        ));
        let piano_simple = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Piano</part-name></score-part>"#,
            &format!(r#"<part id="P1">{}</part>"#, four_notes(1)),
            "Waltz",
        ));
        let flute_mxl = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Piano</part-name></score-part>"#,
            &format!(r#"<part id="P1">{}</part>"#, four_notes(1)),
            "Grade 7 Flute",
        ));
        let guitar_mxl = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Classical Guitar</part-name></score-part>"#,
            &format!(r#"<part id="P1">{}</part>"#, four_notes(1)),
            "Etude",
        ));
        let empty_mxl = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Piano</part-name></score-part>"#,
            r#"<part id="P1"><measure number="1"><attributes><divisions>1</divisions><staves>2</staves></attributes><note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration></note></measure></part>"#,
            "Too Short",
        ));
        let harpsichord_mxl = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Harpsichord</part-name><midi-instrument id="P1-I1"><midi-program>7</midi-program></midi-instrument></score-part>"#,
            &format!(r#"<part id="P1">{}</part>"#, four_notes(2)),
            "Partita",
        ));

        fs::write(sub.join("ok1.mxl"), &piano_grand).unwrap();
        fs::write(sub.join("ok2.mxl"), &piano_simple).unwrap();
        fs::write(sub.join("flute.mxl"), &flute_mxl).unwrap();
        fs::write(sub.join("guitar.mxl"), &guitar_mxl).unwrap();
        fs::write(sub.join("empty.mxl"), &empty_mxl).unwrap();
        fs::write(sub.join("bad.mxl"), b"not a zip file").unwrap();
        fs::write(sub.join("hb.mxl"), &harpsichord_mxl).unwrap();

        let csv_path = tmp.join("PDMX.csv");
        let csv = concat!(
            "mxl,subset:no_license_conflict,subset:deduplicated,n_tracks,tracks,title,subtitle,song_name,composer_name,artist_name,genres\n",
            "./mxl/1/11/ok1.mxl,True,True,1,0,\"Prelude, No. 1\",,,J.S. Bach,,Classical-Baroque\n",
            "./mxl/1/11/ok2.mxl,True,True,1,0,NA,,Waltz,NA,Chopin,NA\n",
            "./mxl/1/11/lic.mxl,False,True,1,0,X,,,Y,,classical\n",
            "./mxl/1/11/dup.mxl,True,False,1,0,X,,,Y,,classical\n",
            "./mxl/1/11/t3.mxl,True,True,3,0-0-0,X,,,Y,,classical\n",
            "./mxl/1/11/vln.mxl,True,True,2,0-40,X,,,Y,,classical\n",
            "./mxl/1/11/flute.mxl,True,True,1,0,Minor Scales - Grade 7 Flute,,,Y,,classical\n",
            "./mxl/1/11/guitar.mxl,True,True,1,0,Etude,,,Y,,classical\n",
            "./mxl/1/11/empty.mxl,True,True,1,0,Too Short,,,Y,,classical\n",
            "./mxl/1/11/bad.mxl,True,True,1,0,Bad,,,Y,,classical\n",
            "./mxl/1/11/hb.mxl,True,True,1,6,Partita,,,Bach,,baroque\n",
            "./mxl/1/11/missing.mxl,True,True,1,0,X,,,Y,,classical\n",
        );
        fs::write(&csv_path, csv).unwrap();

        let out = tmp.join("out");
        let stats = import_pdmx(&PdmxImportOptions {
            csv: csv_path.clone(),
            mxl_root: mxl_root.clone(),
            out: out.clone(),
            limit: None,
            allow_keyboard: false,
            all_instruments: false,
            content_dedup: true,
        })
        .unwrap();
        assert_eq!(stats.rows_seen, 12);
        assert_eq!(stats.rows_kept, 2);
        assert_eq!(stats.dropped_license_conflict, 1);
        assert_eq!(stats.dropped_duplicate, 1);
        assert_eq!(stats.dropped_too_many_parts, 1);
        assert_eq!(stats.dropped_non_piano_program, 2); // vln (0-40) + hb (6)
        assert_eq!(stats.dropped_non_piano_title_keyword, 1); // flute
        assert_eq!(stats.dropped_non_piano_instrument_name, 1); // guitar
        assert_eq!(stats.dropped_no_usable_lines, 1); // empty
        assert_eq!(stats.dropped_parse_failure, 1); // bad
        assert_eq!(stats.dropped_missing_mxl_file, 1); // missing

        let m1: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join("1/11/ok1.meta.json")).unwrap()).unwrap();
        assert_eq!(m1["title"], "Prelude, No. 1");
        assert_eq!(m1["composer"], "J.S. Bach");
        assert_eq!(m1["genres"], serde_json::json!(["classical", "baroque"]));

        let m2: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join("1/11/ok2.meta.json")).unwrap()).unwrap();
        assert_eq!(m2["title"], "Waltz");
        assert_eq!(m2["composer"], "Chopin");
        assert_eq!(m2["genres"], serde_json::json!([]));

        // With allow_keyboard = true, Harpsichord is kept too.
        let out_kb = tmp.join("out_kb");
        let stats_kb = import_pdmx(&PdmxImportOptions {
            csv: csv_path,
            mxl_root,
            out: out_kb,
            limit: None,
            allow_keyboard: true,
            all_instruments: false,
            content_dedup: true,
        })
        .unwrap();
        assert_eq!(stats_kb.rows_kept, 3);
        assert_eq!(stats_kb.dropped_non_piano_program, 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    fn acc(title: &str, favs: u64, grams: std::ops::Range<u32>) -> Accepted {
        Accepted {
            cand: Candidate {
                rel: PathBuf::from(format!("{title}.mxl")),
                src: PathBuf::new(),
                title: Some(title.into()),
                composer: None,
                genres: vec![],
                n_notes: 0,
                n_lyrics: 0,
                title_keys: vec![title_key(title)],
                popularity: (favs, 0),
            },
            grams: grams.collect(),
        }
    }

    #[test]
    fn title_keys_ignore_arrangement_words() {
        assert_eq!(title_key("Megalovania - String Orchestra"), vec!["megalovania"]);
        assert_eq!(title_key("Silent Night for Cello (very simple)"), vec!["night", "silent", "very"]);
        assert!(titles_match(&[title_key("Silent Night")], &[title_key("Silent Night for Cello very simple")]));
        assert!(!titles_match(&[title_key("Silent Night")], &[title_key("Jingle Bells")]));
        assert!(!titles_match(&[title_key("Flute Quartet")], &[title_key("Piano Solo")])); // both empty
    }

    #[test]
    fn dedup_keeps_most_popular_arrangement_per_song() {
        let a = vec![
            acc("Nutcracker Suite", 0, 1000..1400),          // contains the next one; kept
            acc("Nutcracker - Sugar Plum Fairy", 5, 1000..1060),
            acc("Silent Night (easy piano)", 1, 0..40),
            acc("Silent Night - String Quartet", 9, 10..60), // most popular: kept
            acc("Hymn of Praise", 0, 100..140),              // other song
            acc("Unrelated Title", 0, 10..58),               // near-identical content: dropped
            acc("Another Hymn", 0, 100..118),                // shares a tune, different title: kept
        ];
        let (keep, pairs) = dedup_songs(&a);
        assert_eq!(keep, vec![true, true, false, true, true, false, true]);
        assert!(pairs.iter().any(|p| p.dropped == 2 && p.kept == 3 && p.titles));
        assert!(pairs.iter().any(|p| p.dropped == 5 && !p.titles));
        assert_eq!(pairs.len(), 2);
    }
}

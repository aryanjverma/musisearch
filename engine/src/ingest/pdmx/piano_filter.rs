//! Solo-piano filter for PDMX rows: CSV track programs, MusicXML part names and staves,
//! and title/tag keywords.

use crate::ingest::musicxml::{ScoreMetadata, ScorePartInfo};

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

/// Normalize text for token/phrase matching: lowercase words separated by single spaces.
fn normalize_text(raw: &str) -> String {
    crate::ingest::words(raw).join(" ")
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
        "rh" | "r h"
            | "right"
            | "right hand"
            | "main droite"
            | "mano destra"
            | "rechte hand"
            | "md"
            | "m d"
            | "upper"
            | "treble"
            | "treble clef"
            | "r"
    )
}

fn is_left_hand_label(name: &str) -> bool {
    let norm = normalize_text(name);
    matches!(
        norm.as_str(),
        "lh" | "l h"
            | "left"
            | "left hand"
            | "main gauche"
            | "mano sinistra"
            | "linke hand"
            | "mg"
            | "m g"
            | "lower"
            | "bass"
            | "bass clef"
            | "l"
    )
}

fn is_second_piano_label(name: &str) -> bool {
    let norm = normalize_text(name);
    matches!(
        norm.as_str(),
        "piano 2"
            | "piano ii"
            | "pno 2"
            | "pno ii"
            | "pf 2"
            | "secondo"
            | "klavier 2"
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
        "piano 2"
            | "piano ii"
            | "pno 2"
            | "pno ii"
            | "pf 2"
            | "secondo"
            | "klavier 2"
            | "keyboard 2"
    );
    let r1 = matches!(
        nb.as_str(),
        "piano 1" | "piano i" | "pno 1" | "pno i" | "pf 1" | "primo" | "klavier 1" | "keyboard 1"
    );
    let r2 = matches!(
        na.as_str(),
        "piano 2"
            | "piano ii"
            | "pno 2"
            | "pno ii"
            | "pf 2"
            | "secondo"
            | "klavier 2"
            | "keyboard 2"
    );
    (p1 && p2) || (r1 && r2)
}

/// Returns Ok(class) if all CSV `tracks` tokens match piano (or keyboard when allowed).
/// Otherwise returns the specific `FilterDropReason`.
pub fn classify_csv_tracks(
    tracks: &str,
    allow_keyboard: bool,
) -> Result<InstrumentClass, FilterDropReason> {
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
            let has_other_inst = tokens.iter().any(|t| {
                TITLE_INSTRUMENT_TOKENS.contains(t)
                    || *t == "voice"
                    || *t == "vocal"
                    || *t == "harp"
                    || *t == "horn"
                    || *t == "alto"
                    || *t == "bass"
            });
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
    for tag in [
        "(alto)", "(bass)", "(voice)", "(vocal)", "- alto", "- bass", ": alto", ": bass",
    ] {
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
    if tag_tokens.iter().any(|t| {
        matches!(
            *t,
            "flute" | "violin" | "cello" | "choir" | "vocal" | "vocals" | "leadsheet" | "satb"
        )
    }) {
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
fn inspect_part(
    part: &ScorePartInfo,
    allow_keyboard: bool,
) -> Result<InstrumentClass, FilterDropReason> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn is_solo_piano_tracks(tracks: &str) -> bool {
        classify_csv_tracks(tracks, false).is_ok()
    }

    #[test]
    fn gm_program_and_track_classification() {
        // Piano programs (0..=5)
        for p in ["0", "0-0", "1", "2", "3", "4", "5", "0-5"] {
            assert!(is_solo_piano_tracks(p), "expected piano for {p}");
        }
        // Keyboard programs (6, 7, 8, 16..=20) gated behind allow_keyboard
        for p in ["6", "7", "8", "16", "19", "20"] {
            assert!(
                !is_solo_piano_tracks(p),
                "expected rejected by default for {p}"
            );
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
        let p =
            |id: &str, pn: Option<&str>, inm: &[&str], progs: &[u16], staves: u8| ScorePartInfo {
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
}

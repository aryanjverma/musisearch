//! Instrument families for the instrument filter and for picking the melody part.

use super::{ParsedScore, PartInfo};

/// Pseudo-family for scores whose only instrument is a piano.
pub const SOLO_PIANO: &str = "solo piano";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Family {
    Piano,
    Keyboard,
    Voice,
    Guitar,
    Strings,
    Woodwinds,
    Brass,
    Percussion,
    Other,
}

impl Family {
    pub fn name(self) -> &'static str {
        match self {
            Family::Piano => "piano",
            Family::Keyboard => "keyboard",
            Family::Voice => "voice",
            Family::Guitar => "guitar",
            Family::Strings => "strings",
            Family::Woodwinds => "woodwinds",
            Family::Brass => "brass",
            Family::Percussion => "percussion",
            Family::Other => "other",
        }
    }
}

/// Lowercased words of `s` (letters and digits).
fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Keyword table, checked in order: specific instruments before voice ranges, because
/// "alto sax", "tenor trombone", "bass guitar" and "baritone horn" are not singers.
const NAME_FAMILIES: &[(&[&str], Family)] = &[
    (
        &[
            "drum",
            "drums",
            "drumset",
            "drumkit",
            "percussion",
            "snare",
            "cymbal",
            "cymbals",
            "hihat",
            "timpani",
            "timpano",
            "triangle",
            "tambourine",
            "cajon",
            "bongo",
            "bongos",
            "conga",
            "congas",
        ],
        Family::Percussion,
    ),
    (
        &[
            "xylophone",
            "marimba",
            "vibraphone",
            "vibes",
            "glockenspiel",
            "glock",
            "celesta",
            "tubular",
            "chimes",
            "bells",
            "handbells",
            "kalimba",
            "steelpan",
        ],
        Family::Percussion,
    ),
    (
        &[
            "sax",
            "saxophone",
            "saxofon",
            "saxophon",
            "flute",
            "flutes",
            "piccolo",
            "fife",
            "recorder",
            "blockflöte",
            "clarinet",
            "clarinets",
            "klarinette",
            "clarinete",
            "oboe",
            "oboes",
            "bassoon",
            "bassoons",
            "fagott",
            "contrabassoon",
            "cor anglais",
            "english horn",
            "ocarina",
            "harmonica",
            "pan",
            "panflute",
            "whistle",
            "bagpipe",
            "bagpipes",
            "shakuhachi",
            "dizi",
            "melodica",
        ],
        Family::Woodwinds,
    ),
    (
        &[
            "trumpet",
            "trumpets",
            "trompete",
            "trompeta",
            "cornet",
            "flugelhorn",
            "flügelhorn",
            "horn",
            "horns",
            "trombone",
            "trombones",
            "posaune",
            "tuba",
            "tubas",
            "euphonium",
            "sousaphone",
            "mellophone",
            "baritone horn",
            "bugle",
        ],
        Family::Brass,
    ),
    (
        &[
            "guitar",
            "guitars",
            "gitarre",
            "guitarra",
            "ukulele",
            "uke",
            "banjo",
            "mandolin",
            "mandoline",
            "lute",
            "bouzouki",
            "sitar",
            "koto",
            "shamisen",
            "balalaika",
            "oud",
            "bass guitar",
            "electric bass",
            "fretless",
        ],
        Family::Guitar,
    ),
    (
        &[
            "violin",
            "violins",
            "violine",
            "violino",
            "fiddle",
            "viola",
            "violas",
            "bratsche",
            "cello",
            "cellos",
            "violoncello",
            "violoncelle",
            "contrabass",
            "contrabasso",
            "kontrabass",
            "double bass",
            "doublebass",
            "harp",
            "erhu",
            "strings",
            "string",
        ],
        Family::Strings,
    ),
    (
        &[
            "organ",
            "orgel",
            "harpsichord",
            "cembalo",
            "clavichord",
            "clavinet",
            "accordion",
            "akkordeon",
            "harmonium",
            "synth",
            "synthesizer",
            "keyboard",
            "keyboards",
            "keys",
            "rhodes",
            "epiano",
            "e piano",
            "electric piano",
        ],
        Family::Keyboard,
    ),
    (
        &[
            "piano",
            "pianoforte",
            "klavier",
            "pf",
            "pno",
            "piano right hand",
            "right hand",
            "left hand",
            "rh",
            "lh",
        ],
        Family::Piano,
    ),
    (
        &[
            "voice",
            "voices",
            "vocal",
            "vocals",
            "vox",
            "soprano",
            "sopran",
            "mezzo",
            "alto",
            "contralto",
            "tenor",
            "baritone",
            "bass voice",
            "choir",
            "chorus",
            "chor",
            "coro",
            "satb",
            "singer",
            "lead vocal",
            "canto",
        ],
        Family::Voice,
    ),
];

/// Classify a free-text part or instrument name, if any keyword matches.
pub fn family_from_name(name: &str) -> Option<Family> {
    let ws = words(name);
    if ws.is_empty() {
        return None;
    }
    let joined = format!(" {} ", ws.join(" "));
    for (keys, fam) in NAME_FAMILIES {
        for k in *keys {
            let hit = if k.contains(' ') {
                joined.contains(&format!(" {k} "))
            } else {
                ws.iter().any(|w| w == k)
            };
            if hit {
                return Some(*fam);
            }
        }
    }
    None
}

/// Classify a 0-based General MIDI program.
pub fn family_from_program(p: u8) -> Family {
    match p {
        0..=5 => Family::Piano,
        6..=7 | 16..=21 | 80..=103 => Family::Keyboard,
        8..=15 | 47 | 108 | 112..=119 => Family::Percussion,
        22 | 64..=79 | 109 | 111 => Family::Woodwinds,
        24..=39 | 104..=107 => Family::Guitar,
        40..=46 | 48..=51 | 110 => Family::Strings,
        52..=54 => Family::Voice,
        56..=63 => Family::Brass,
        _ => Family::Other,
    }
}

/// Family of one part. Names win over MIDI programs (MusicXML exports often leave the
/// default piano program on non-piano parts); an unnamed 1-staff "piano" is `Other`
/// because untitled folk/ABC imports default to program 0.
pub fn part_family(p: &PartInfo) -> Family {
    let named = [p.name.as_deref(), p.instrument.as_deref()]
        .into_iter()
        .flatten()
        .find_map(family_from_name);
    if let Some(f) = named {
        return f;
    }
    match p.program.map(family_from_program) {
        Some(Family::Piano) | None if p.staves >= 2 => Family::Piano,
        Some(Family::Piano) | None => Family::Other,
        Some(f) => f,
    }
}

/// Sorted family names of the parts that carry notes, plus [`SOLO_PIANO`] when piano is the
/// only one.
pub fn score_families(score: &ParsedScore) -> Vec<String> {
    let mut fams: Vec<Family> = score
        .parts
        .iter()
        .filter(|p| p.notes > 0)
        .map(part_family)
        .collect();
    fams.sort();
    fams.dedup();
    let mut out: Vec<String> = fams.iter().map(|f| f.name().to_string()).collect();
    if fams == [Family::Piano] {
        out.push(SOLO_PIANO.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &str, program: Option<u8>, staves: u8) -> PartInfo {
        PartInfo {
            name: (!name.is_empty()).then(|| name.to_string()),
            program,
            staves,
            notes: 10,
            ..Default::default()
        }
    }

    #[test]
    fn names_beat_programs_and_voice_ranges() {
        assert_eq!(
            part_family(&part("Alto Saxophone", Some(0), 1)),
            Family::Woodwinds
        );
        assert_eq!(part_family(&part("Tenor Trombone", None, 1)), Family::Brass);
        assert_eq!(part_family(&part("Bass Guitar", None, 1)), Family::Guitar);
        assert_eq!(part_family(&part("Soprano", Some(52), 1)), Family::Voice);
        assert_eq!(part_family(&part("Violin I", Some(0), 1)), Family::Strings);
        assert_eq!(part_family(&part("Piano", Some(0), 2)), Family::Piano);
        assert_eq!(part_family(&part("Drumset", None, 1)), Family::Percussion);
        assert_eq!(part_family(&part("French Horn", None, 1)), Family::Brass);
    }

    #[test]
    fn unnamed_parts_fall_back_to_program_and_staves() {
        assert_eq!(part_family(&part("", Some(0), 2)), Family::Piano);
        assert_eq!(part_family(&part("", Some(0), 1)), Family::Other);
        assert_eq!(part_family(&part("", Some(40), 1)), Family::Strings);
        assert_eq!(part_family(&part("P1", Some(73), 1)), Family::Woodwinds);
    }

    #[test]
    fn solo_piano_tag() {
        let mut s = ParsedScore {
            format: crate::model::Format::Musicxml,
            title: None,
            composer: None,
            parts: vec![part("Piano", Some(0), 2)],
            notes: vec![],
            key: None,
            time_sig: None,
            tempo: None,
            measure_count: 0,
            measure_labels: vec![],
        };
        assert_eq!(score_families(&s), vec!["piano", SOLO_PIANO]);
        s.parts.push(part("Violin", Some(40), 1));
        assert_eq!(score_families(&s), vec!["piano", "strings"]);
    }
}

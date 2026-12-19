//! Compressed MusicXML (.mxl) reading.

use super::IngestError;
use std::io::{Cursor, Read};

/// Extract the root MusicXML document from an .mxl archive.
/// Uses META-INF/container.xml's first rootfile; falls back to the first
/// non-META-INF .xml/.musicxml entry.
pub fn read_mxl(bytes: &[u8]) -> Result<Vec<u8>, IngestError> {
    let err = |e: zip::result::ZipError| IngestError::Mxl(e.to_string());
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(err)?;
    let mut root: Option<String> = None;
    if let Ok(mut f) = zip.by_name("META-INF/container.xml") {
        let mut s = String::new();
        f.read_to_string(&mut s)?;
        root = rootfile_path(&s);
    }
    let root = match root {
        Some(r) => r,
        None => zip
            .file_names()
            .filter_map(|n| n.ok().map(|n| n.into_owned()))
            .filter(|n| !n.starts_with("META-INF/"))
            .find(|n| n.ends_with(".xml") || n.ends_with(".musicxml"))
            .ok_or_else(|| IngestError::Mxl("no rootfile found".into()))?,
    };
    let mut f = zip.by_name(&root).map_err(err)?;
    let mut out = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut out)?;
    Ok(out)
}

fn rootfile_path(container: &str) -> Option<String> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(container);
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.local_name().as_ref() == "rootfile" => {
                for a in e.attributes().flatten() {
                    if a.key.local_name().as_ref() == "full-path" {
                        return Some(a.value.into_owned());
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => return None,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_mxl(container: Option<&str>, name: &str, body: &str) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        if let Some(c) = container {
            w.start_file("META-INF/container.xml", opts).unwrap();
            w.write_all(c.as_bytes()).unwrap();
        }
        w.start_file(name, opts).unwrap();
        w.write_all(body.as_bytes()).unwrap();
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_rootfile_from_container() {
        let c = r#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="score/x.xml" media-type="application/vnd.recordare.musicxml+xml"/></rootfiles></container>"#;
        let z = make_mxl(Some(c), "score/x.xml", "<score-partwise/>");
        assert_eq!(read_mxl(&z).unwrap(), b"<score-partwise/>");
    }

    #[test]
    fn falls_back_without_container() {
        let z = make_mxl(None, "a.musicxml", "<x/>");
        assert_eq!(read_mxl(&z).unwrap(), b"<x/>");
    }

    #[test]
    fn rejects_garbage() {
        assert!(read_mxl(b"not a zip").is_err());
    }
}

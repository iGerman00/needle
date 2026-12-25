//! CSV and JSON for spreadsheets, scripts and other tools.

use std::io::{self, Write};
use std::path::Path;

use needle_core::{Analysis, Notation, Source, key::note_name};

fn cell(s: &str) -> String {
    // A leading = + - @ would run as a formula in a spreadsheet.
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

fn source(s: Source) -> &'static str {
    match s {
        Source::Audio => "audio",
        Source::Name => "name",
        Source::Tag => "tag",
        Source::You => "corrected",
    }
}

pub fn csv<'a>(out: &mut dyn Write, rows: impl Iterator<Item = (&'a Path, &'a Analysis)>, trust_labels: bool, notation: Notation) -> io::Result<()> {
    writeln!(out, "file,type,form,bpm,bpm_source,key,key_source,camelot,seconds,lufs,peak_dbtp,energy,dance,brightness,mood,tuning_cents,path,key_guess,title,artist,album,genre,year")?;
    for (path, a) in rows {
        let bpm = a.bpm(trust_labels);
        let key = a.key(trust_labels);
        let note = a.note(trust_labels);
        let tags = a.tags.as_deref().map_or([&None; 5], |t| [&t.title, &t.artist, &t.album, &t.genre, &t.year]);
        let key_text = key.map(|k| k.0.show(notation)).or(note.map(|n| note_name(n.0, notation).to_string()));
        writeln!(
            out,
            "{},{},{},{},{},{},{},{},{:.3},{:.1},{:.1},{:.0},{:.0},{:.0},{:.0},{:.0},{},{},{}",
            cell(&path.file_name().unwrap_or_default().to_string_lossy()),
            a.kind(trust_labels).0.label(),
            a.form().label(),
            bpm.map_or(String::new(), |b| b.0.to_string()),
            bpm.map_or("", |b| source(b.1)),
            key_text.unwrap_or_default(),
            key.map(|k| k.1).or(note.map(|n| n.1)).map_or("", source),
            key.map_or(String::new(), |k| k.0.show(Notation::Camelot)),
            a.seconds,
            a.levels.lufs,
            a.levels.peak_db,
            a.character.energy * 100.0,
            a.character.dance * 100.0,
            a.character.bright * 100.0,
            a.character.mood * 100.0,
            a.tuning,
            cell(&path.to_string_lossy()),
            a.guess(trust_labels).map_or(String::new(), |g| g.show(notation)),
            tags.map(|t| t.as_deref().map_or(String::new(), cell)).join(","),
        )?;
    }
    Ok(())
}

pub fn json<'a>(out: &mut dyn Write, rows: impl Iterator<Item = (&'a Path, &'a Analysis)>, trust_labels: bool) -> io::Result<()> {
    for (path, a) in rows {
        let mut v = serde_json::to_value(a)?;
        if let Some(o) = v.as_object_mut() {
            o.remove("thumb");
            o.remove("print");
            o.insert("path".into(), path.to_string_lossy().into());
            o.insert("type".into(), a.kind(trust_labels).0.label().into());
            o.insert("form".into(), a.form().label().into());
            o.insert("bpm".into(), a.bpm(trust_labels).map(|b| b.0).into());
            o.insert("key".into(), a.key(trust_labels).map(|k| k.0.to_string()).into());
            o.insert("key_guess".into(), a.guess(trust_labels).map(|g| g.show(Notation::Sharps)).into());
        }
        writeln!(out, "{v}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::cell;

    #[test]
    fn cells_are_quoted_and_inert() {
        assert_eq!(cell("a,b"), "\"a,b\"");
        assert_eq!(cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(cell("=HYPERLINK(1)"), "'=HYPERLINK(1)");
    }
}

//! A small example format with UTF-8 byte offsets. Load into a new document
//! and validate every run before replacing the user's current buffer.
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};
use xrack::{Color, RichDocument, StyledLink, StyledRun, StyledText, TextStyle};

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    text: String,
    runs: Vec<Run>,
    links: Vec<(usize, usize, String)>,
}

#[derive(Serialize, Deserialize)]
struct Run {
    start: usize,
    end: usize,
    bold: bool,
    italic: bool,
    underline: bool,
    strikethrough: bool,
    monospace: bool,
    color: Option<u32>,
}

pub fn read(path: &Path) -> io::Result<RichDocument> {
    let content = fs::read_to_string(path)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let styled = match ext.as_str() {
        "xrdoc" => {
            let doc: File = serde_json::from_str(&content)?;
            if doc.version != 1 {
                return Err(io::Error::other("Unsupported document version"));
            }
            let runs = doc
                .runs
                .into_iter()
                .map(|r| StyledRun {
                    start: r.start,
                    end: r.end,
                    style: TextStyle {
                        bold: r.bold,
                        italic: r.italic,
                        underline: r.underline,
                        strikethrough: r.strikethrough,
                        monospace: r.monospace,
                        color: r.color.map(Color),
                    },
                })
                .collect();
            let links = doc
                .links
                .into_iter()
                .map(|(start, end, href)| StyledLink {
                    start,
                    end,
                    href: href.into(),
                })
                .collect();
            StyledText::from_parts(doc.text, runs, links).map_err(io::Error::other)?
        }
        "md" | "markdown" => StyledText::from_markdown(&content).map_err(io::Error::other)?,
        _ => return Ok(RichDocument::from_text(&content)),
    };
    RichDocument::from_styled_text(styled).map_err(io::Error::other)
}

pub fn save(path: &Path, styled: &StyledText) -> io::Result<()> {
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("xrdoc"))
    {
        return Err(io::Error::other(
            "Choose a .xrdoc filename to preserve formatting",
        ));
    }
    let file = File {
        version: 1,
        text: styled.text().to_owned(),
        runs: styled
            .runs()
            .iter()
            .map(|r| Run {
                start: r.start,
                end: r.end,
                bold: r.style.bold,
                italic: r.style.italic,
                underline: r.style.underline,
                strikethrough: r.style.strikethrough,
                monospace: r.style.monospace,
                color: r.style.color.map(|c| c.0),
            })
            .collect(),
        links: styled
            .links()
            .iter()
            .map(|l| (l.start, l.end, l.href.to_string()))
            .collect(),
    };
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(temp.as_file_mut(), &file)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatted_text_round_trips_and_invalid_offsets_are_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.xrdoc");
        let source = StyledText::from_markdown("**North** and [river](field)\n\n👩‍💻").unwrap();
        let text = RichDocument::from_styled_text(source)
            .unwrap()
            .styled_text()
            .unwrap();
        save(&path, &text).unwrap();
        let readback = read(&path).unwrap();
        assert_eq!(readback.styled_text().unwrap(), text);
        assert!(!readback.can_undo());
        fs::write(
            &path,
            r#"{"version":1,"text":"北","runs":[],"links":[[0,1,"a"]]}"#,
        )
        .unwrap();
        assert!(read(&path).is_err());
        let plain = temp.path().join("notes.txt");
        fs::write(&plain, "original").unwrap();
        assert!(save(&plain, &text).is_err());
        assert_eq!(fs::read_to_string(plain).unwrap(), "original");
    }
}

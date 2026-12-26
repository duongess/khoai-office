use quick_xml::events::Event;
use quick_xml::Reader;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

pub struct TextDocument {
    pub text: String,
}

pub fn read(path: &Path) -> Result<TextDocument, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|error| error.to_string())?;
    let mut xml = String::new();
    archive
        .by_name("word/document.xml")
        .map_err(|error| format!("DOCX has no document body: {error}"))?
        .read_to_string(&mut xml)
        .map_err(|error| error.to_string())?;
    parse_text(&xml).map(|text| TextDocument { text })
}

fn parse_text(xml: &str) -> Result<String, String> {
    let mut reader = Reader::from_str(xml);
    let mut output = String::new();
    let mut in_text = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) if element.name().as_ref() == b"w:t" => in_text = true,
            Ok(Event::Empty(element)) if element.name().as_ref() == b"w:tab" => output.push('\t'),
            Ok(Event::Empty(element)) if element.name().as_ref() == b"w:br" => output.push('\n'),
            Ok(Event::Text(text)) if in_text => {
                output.push_str(&text.unescape().map_err(|error| error.to_string())?);
            }
            Ok(Event::End(element)) if element.name().as_ref() == b"w:t" => in_text = false,
            Ok(Event::End(element)) if element.name().as_ref() == b"w:tc" => output.push('\t'),
            Ok(Event::End(element)) if element.name().as_ref() == b"w:p" => output.push('\n'),
            Ok(Event::Eof) => break,
            Err(error) => return Err(format!("Could not parse DOCX text: {error}")),
            _ => {}
        }
    }
    Ok(output.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::parse_text;

    #[test]
    fn extracts_paragraphs_and_decodes_entities() {
        let xml = r#"<w:document><w:p><w:r><w:t>Tiếng Việt &amp; Rust</w:t></w:r></w:p><w:p><w:r><w:t>Second line</w:t></w:r></w:p></w:document>"#;
        assert_eq!(parse_text(xml).unwrap(), "Tiếng Việt & Rust\nSecond line");
    }
}

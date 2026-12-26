use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

pub struct TextDocument {
    pub blocks: Vec<Block>,
}

pub enum Block {
    Heading { level: u8, text: String },
    Paragraph(String),
    Table(Vec<Vec<String>>),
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
    parse_blocks(&xml).map(|blocks| TextDocument { blocks })
}

fn local_name(name: &[u8]) -> &[u8] {
    name.rsplit(|byte| *byte == b':').next().unwrap_or(name)
}

fn attribute(element: &BytesStart<'_>, key: &[u8]) -> Result<Option<String>, String> {
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|error| error.to_string())?;
        if local_name(attribute.key.as_ref()) == key {
            return attribute
                .unescape_value()
                .map(|value| Some(value.into_owned()))
                .map_err(|error| error.to_string());
        }
    }
    Ok(None)
}

fn heading_level(style: &str) -> Option<u8> {
    let style = style.to_ascii_lowercase();
    if style == "title" || style == "subtitle" {
        return Some(1);
    }
    style
        .strip_prefix("heading")
        .and_then(|number| number.trim().parse::<u8>().ok())
        .filter(|level| (1..=9).contains(level))
}

#[derive(Default)]
struct Paragraph {
    text: String,
    heading: Option<u8>,
}

fn parse_blocks(xml: &str) -> Result<Vec<Block>, String> {
    let mut reader = Reader::from_str(xml);
    let mut blocks = Vec::new();
    let mut paragraph: Option<Paragraph> = None;
    let mut table: Option<Vec<Vec<String>>> = None;
    let mut row: Option<Vec<String>> = None;
    let mut cell: Option<String> = None;
    let mut table_depth = 0;
    let mut in_text = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => match local_name(element.name().as_ref()) {
                b"tbl" => {
                    if table_depth == 0 {
                        table = Some(Vec::new());
                    }
                    table_depth += 1;
                }
                b"tr" if table_depth == 1 => row = Some(Vec::new()),
                b"tc" if table_depth == 1 => cell = Some(String::new()),
                b"p" => paragraph = Some(Paragraph::default()),
                b"pStyle" | b"outlineLvl" => set_heading(&element, paragraph.as_mut())?,
                b"t" => in_text = true,
                b"tab" => push_control(&mut paragraph, '\t'),
                b"br" | b"cr" => push_control(&mut paragraph, '\n'),
                _ => {}
            },
            Ok(Event::Empty(element)) => match local_name(element.name().as_ref()) {
                b"pStyle" | b"outlineLvl" => set_heading(&element, paragraph.as_mut())?,
                b"tab" => push_control(&mut paragraph, '\t'),
                b"br" | b"cr" => push_control(&mut paragraph, '\n'),
                _ => {}
            },
            Ok(Event::Text(text)) if in_text => {
                if let Some(paragraph) = paragraph.as_mut() {
                    paragraph
                        .text
                        .push_str(&text.unescape().map_err(|error| error.to_string())?);
                }
            }
            Ok(Event::End(element)) => match local_name(element.name().as_ref()) {
                b"t" => in_text = false,
                b"p" => {
                    if let Some(paragraph) = paragraph.take() {
                        let text = paragraph.text.trim().to_owned();
                        if !text.is_empty() {
                            if let Some(cell) = cell.as_mut() {
                                if !cell.is_empty() {
                                    cell.push('\n');
                                }
                                cell.push_str(&text);
                            } else if table_depth == 0 {
                                blocks.push(match paragraph.heading {
                                    Some(level) => Block::Heading { level, text },
                                    None => Block::Paragraph(text),
                                });
                            }
                        }
                    }
                }
                b"tc" if table_depth == 1 => {
                    if let (Some(row), Some(cell)) = (row.as_mut(), cell.take()) {
                        row.push(cell);
                    }
                }
                b"tr" if table_depth == 1 => {
                    if let (Some(table), Some(row)) = (table.as_mut(), row.take()) {
                        table.push(row);
                    }
                }
                b"tbl" if table_depth > 0 => {
                    table_depth -= 1;
                    if table_depth == 0 {
                        if let Some(table) = table.take() {
                            if !table.is_empty() {
                                blocks.push(Block::Table(table));
                            }
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(error) => return Err(format!("Could not parse DOCX text: {error}")),
            _ => {}
        }
    }
    Ok(blocks)
}

fn push_control(paragraph: &mut Option<Paragraph>, character: char) {
    if let Some(paragraph) = paragraph.as_mut() {
        paragraph.text.push(character);
    }
}

fn set_heading(element: &BytesStart<'_>, paragraph: Option<&mut Paragraph>) -> Result<(), String> {
    if let (Some(paragraph), Some(value)) = (paragraph, attribute(element, b"val")?) {
        paragraph.heading = if local_name(element.name().as_ref()) == b"outlineLvl" {
            value
                .parse::<u8>()
                .ok()
                .and_then(|level| level.checked_add(1))
        } else {
            heading_level(&value)
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    #[test]
    fn extracts_headings_paragraphs_and_table_cells() {
        let xml = r#"<w:document xmlns:w="urn:test"><w:body>
            <w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Tiếng Việt &amp; Rust</w:t></w:r></w:p>
            <w:p><w:r><w:t>First</w:t><w:tab/><w:t>line</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc>
            <w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p><w:p><w:r><w:t>C</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            </w:body></w:document>"#;
        let blocks = parse_blocks(xml).unwrap();
        assert!(
            matches!(&blocks[0], Block::Heading { level: 2, text } if text == "Tiếng Việt & Rust")
        );
        assert!(matches!(&blocks[1], Block::Paragraph(text) if text == "First\tline"));
        assert!(
            matches!(&blocks[2], Block::Table(rows) if rows == &vec![vec!["A".to_owned(), "B\nC".to_owned()]])
        );

        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let input =
            std::env::temp_dir().join(format!("khoai-docx-{}-{suffix}.docx", std::process::id()));
        let mut zip = ZipWriter::new(File::create(&input).unwrap());
        zip.start_file("word/document.xml", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
        zip.finish().unwrap();
        assert_eq!(read(&input).unwrap().blocks.len(), 3);
        std::fs::remove_file(input).unwrap();
    }
}

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::hash_map::DefaultHasher;
use std::fs::{File, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::{Read, Seek, Write};
use std::path::Path;
use std::sync::Arc;
use zip::ZipArchive;

pub struct Presentation {
    pub slides: Vec<Slide>,
    pub media: Vec<MediaFile>,
}

pub struct Slide {
    pub number: usize,
    pub paragraphs: Vec<String>,
    pub media_paths: Vec<String>,
}

#[derive(Clone)]
pub struct MediaFile {
    pub path: String,
    pub bytes: Arc<[u8]>,
    pub preview_uri: String,
}

/// Saves one embedded asset to a new path without replacing any existing file.
pub fn export_media(media: &MediaFile, output_path: &Path) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output_path)
        .map_err(|error| format!("Could not create {}: {error}", output_path.display()))?;
    file.write_all(&media.bytes)
        .map_err(|error| error.to_string())
}

pub fn read(path: &Path) -> Result<Presentation, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|error| error.to_string())?;
    read_archive(&mut archive)
}

fn read_archive<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<Presentation, String> {
    let mut slide_files: Vec<_> = archive
        .file_names()
        .filter_map(|name| {
            let number = name
                .strip_prefix("ppt/slides/slide")?
                .strip_suffix(".xml")?;
            number
                .parse::<usize>()
                .ok()
                .map(|number| (number, name.to_owned()))
        })
        .collect();
    slide_files.sort_by_key(|(number, _)| *number);
    let mut slides = Vec::with_capacity(slide_files.len());
    for (number, name) in slide_files {
        let xml = read_xml(archive, &name)?;
        let (paragraphs, relation_ids) = parse_slide(&xml)?;
        let relations_name = format!("ppt/slides/_rels/slide{number}.xml.rels");
        let media_paths = match archive.by_name(&relations_name) {
            Ok(mut file) => {
                let mut xml = String::new();
                file.read_to_string(&mut xml)
                    .map_err(|error| error.to_string())?;
                parse_media_relations(&xml, &relation_ids)?
            }
            Err(zip::result::ZipError::FileNotFound) => Vec::new(),
            Err(error) => return Err(error.to_string()),
        };
        slides.push(Slide {
            number,
            paragraphs,
            media_paths,
        });
    }

    let mut media_names: Vec<_> = archive
        .file_names()
        .filter(|name| name.starts_with("ppt/media/") && !name.ends_with('/'))
        .map(str::to_owned)
        .collect();
    media_names.sort();
    let mut media = Vec::with_capacity(media_names.len());
    for path in media_names {
        let mut bytes = Vec::new();
        archive
            .by_name(&path)
            .map_err(|error| error.to_string())?
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        let mut hasher = DefaultHasher::new();
        path.hash(&mut hasher);
        bytes.hash(&mut hasher);
        media.push(MediaFile {
            path,
            bytes: bytes.into(),
            preview_uri: format!("bytes://pptx/{:x}", hasher.finish()),
        });
    }
    Ok(Presentation { slides, media })
}

fn read_xml<R: Read + Seek>(archive: &mut ZipArchive<R>, name: &str) -> Result<String, String> {
    let mut xml = String::new();
    archive
        .by_name(name)
        .map_err(|error| error.to_string())?
        .read_to_string(&mut xml)
        .map_err(|error| format!("Could not read {name}: {error}"))?;
    Ok(xml)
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

fn parse_slide(xml: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let mut reader = Reader::from_str(xml);
    let mut paragraphs = Vec::new();
    let mut paragraph: Option<String> = None;
    let mut relation_ids = Vec::new();
    let mut in_text = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => match local_name(element.name().as_ref()) {
                b"p" => paragraph = Some(String::new()),
                b"t" => in_text = true,
                b"blip" => {
                    if let Some(id) = attribute(&element, b"embed")? {
                        relation_ids.push(id);
                    }
                }
                b"br" => {
                    if let Some(paragraph) = paragraph.as_mut() {
                        paragraph.push('\n');
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(element)) => match local_name(element.name().as_ref()) {
                b"blip" => {
                    if let Some(id) = attribute(&element, b"embed")? {
                        relation_ids.push(id);
                    }
                }
                b"br" => {
                    if let Some(paragraph) = paragraph.as_mut() {
                        paragraph.push('\n');
                    }
                }
                _ => {}
            },
            Ok(Event::Text(text)) if in_text => {
                if let Some(paragraph) = paragraph.as_mut() {
                    paragraph.push_str(&text.unescape().map_err(|error| error.to_string())?);
                }
            }
            Ok(Event::End(element)) => match local_name(element.name().as_ref()) {
                b"t" => in_text = false,
                b"p" => {
                    if let Some(paragraph) = paragraph.take() {
                        let paragraph = paragraph.trim();
                        if !paragraph.is_empty() {
                            paragraphs.push(paragraph.to_owned());
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(error) => return Err(format!("Could not parse slide XML: {error}")),
            _ => {}
        }
    }
    Ok((paragraphs, relation_ids))
}

fn parse_media_relations(xml: &str, ids: &[String]) -> Result<Vec<String>, String> {
    let mut reader = Reader::from_str(xml);
    let mut paths = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) | Ok(Event::Empty(element))
                if local_name(element.name().as_ref()) == b"Relationship" =>
            {
                let id = attribute(&element, b"Id")?;
                let target = attribute(&element, b"Target")?;
                let mode = attribute(&element, b"TargetMode")?;
                if let (Some(id), Some(target)) = (id, target) {
                    if ids.contains(&id) && mode.as_deref() != Some("External") {
                        if let Some(name) = target.rsplit('/').next() {
                            let path = format!("ppt/media/{name}");
                            if !paths.contains(&path) {
                                paths.push(path);
                            }
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(error) => return Err(format!("Could not parse slide relationships: {error}")),
            _ => {}
        }
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use std::time::{SystemTime, UNIX_EPOCH};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    #[test]
    fn reads_slides_in_numeric_order_and_associates_embedded_media() {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in [
            ("ppt/slides/slide10.xml", "<p:sld><a:p><a:r><a:t>Ten</a:t></a:r></a:p></p:sld>"),
            ("ppt/slides/slide2.xml", "<p:sld><a:p><a:r><a:t>Xin &amp; chào</a:t></a:r></a:p><a:blip r:embed=\"rId1\"/></p:sld>"),
            ("ppt/slides/_rels/slide2.xml.rels", "<Relationships><Relationship Id=\"rId1\" Target=\"../media/picture.png\"/></Relationships>"),
            ("ppt/media/picture.png", "image bytes"),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let presentation = read_archive(&mut archive).unwrap();
        assert_eq!(
            presentation
                .slides
                .iter()
                .map(|slide| slide.number)
                .collect::<Vec<_>>(),
            [2, 10]
        );
        assert_eq!(presentation.slides[0].paragraphs, ["Xin & chào"]);
        assert_eq!(
            presentation.slides[0].media_paths,
            ["ppt/media/picture.png"]
        );
        assert_eq!(presentation.media[0].bytes.as_ref(), b"image bytes");
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let output =
            std::env::temp_dir().join(format!("khoai-media-{}-{suffix}.png", std::process::id()));
        export_media(&presentation.media[0], &output).unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"image bytes");
        assert!(export_media(&presentation.media[0], &output).is_err());
        std::fs::remove_file(output).unwrap();
    }
}

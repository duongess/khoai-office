use crate::core::style::{rgb, TextRun, TextStyle};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, Writer};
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
    pub slide_size: SlideSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlideSize {
    pub cx: i64,
    pub cy: i64,
}

impl Default for SlideSize {
    fn default() -> Self {
        Self {
            cx: 12_192_000,
            cy: 6_858_000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeBounds {
    pub x: i64,
    pub y: i64,
    pub cx: i64,
    pub cy: i64,
}

pub struct SlideShape {
    pub bounds: Option<ShapeBounds>,
    pub paragraphs: Vec<Vec<TextRun>>,
    pub media_path: Option<String>,
    pub preset: Option<String>,
    pub fill: Option<[u8; 3]>,
    pub outline: Option<ShapeOutline>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeOutline {
    pub width: i64,
    pub color: [u8; 3],
}

pub struct Slide {
    pub number: usize,
    pub paragraphs: Vec<String>,
    pub styled_paragraphs: Vec<Vec<TextRun>>,
    pub media_paths: Vec<String>,
    pub shapes: Vec<SlideShape>,
}

#[derive(Default)]
struct ShapeBuilder {
    x: Option<i64>,
    y: Option<i64>,
    cx: Option<i64>,
    cy: Option<i64>,
    paragraphs: Vec<Vec<TextRun>>,
    relation_id: Option<String>,
    is_auto_shape: bool,
    preset: Option<String>,
    fill: Option<[u8; 3]>,
    outline_width: Option<i64>,
    outline_color: Option<[u8; 3]>,
}

impl ShapeBuilder {
    fn bounds(&self) -> Option<ShapeBounds> {
        let (x, y, cx, cy) = (self.x?, self.y?, self.cx?, self.cy?);
        (cx > 0 && cy > 0).then_some(ShapeBounds { x, y, cx, cy })
    }
}

#[derive(Default)]
struct GroupTransform {
    x: Option<i64>,
    y: Option<i64>,
    cx: Option<i64>,
    cy: Option<i64>,
    child_x: Option<i64>,
    child_y: Option<i64>,
    child_cx: Option<i64>,
    child_cy: Option<i64>,
}

impl GroupTransform {
    fn apply(&self, bounds: ShapeBounds) -> ShapeBounds {
        let sx = self
            .cx
            .zip(self.child_cx)
            .filter(|(_, child)| *child > 0)
            .map_or(1.0, |(outer, child)| outer as f64 / child as f64);
        let sy = self
            .cy
            .zip(self.child_cy)
            .filter(|(_, child)| *child > 0)
            .map_or(1.0, |(outer, child)| outer as f64 / child as f64);
        ShapeBounds {
            x: (self.x.unwrap_or(0) as f64 + (bounds.x - self.child_x.unwrap_or(0)) as f64 * sx)
                .round() as i64,
            y: (self.y.unwrap_or(0) as f64 + (bounds.y - self.child_y.unwrap_or(0)) as f64 * sy)
                .round() as i64,
            cx: (bounds.cx as f64 * sx).round() as i64,
            cy: (bounds.cy as f64 * sy).round() as i64,
        }
    }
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
    let slide_size = match archive.by_name("ppt/presentation.xml") {
        Ok(mut file) => {
            let mut xml = String::new();
            file.read_to_string(&mut xml)
                .map_err(|error| error.to_string())?;
            parse_slide_size(&xml)?.unwrap_or_default()
        }
        Err(zip::result::ZipError::FileNotFound) => SlideSize::default(),
        Err(error) => return Err(error.to_string()),
    };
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
        let (paragraphs, styled_paragraphs, relation_ids, parsed_shapes) = parse_slide(&xml)?;
        let relations_name = format!("ppt/slides/_rels/slide{number}.xml.rels");
        let relations = match archive.by_name(&relations_name) {
            Ok(mut file) => {
                let mut xml = String::new();
                file.read_to_string(&mut xml)
                    .map_err(|error| error.to_string())?;
                parse_media_relations(&xml, &relation_ids)?
            }
            Err(zip::result::ZipError::FileNotFound) => Vec::new(),
            Err(error) => return Err(error.to_string()),
        };
        let mut media_paths = Vec::new();
        for (_, path) in &relations {
            if !media_paths.contains(path) {
                media_paths.push(path.clone());
            }
        }
        let shapes = parsed_shapes
            .into_iter()
            .map(|shape| SlideShape {
                bounds: shape.bounds(),
                paragraphs: shape.paragraphs,
                preset: shape.preset,
                fill: shape.fill,
                outline: shape.outline_color.map(|color| ShapeOutline {
                    width: shape.outline_width.unwrap_or(12_700),
                    color,
                }),
                media_path: shape.relation_id.and_then(|id| {
                    relations
                        .iter()
                        .find(|(relation_id, _)| *relation_id == id)
                        .map(|(_, path)| path.clone())
                }),
            })
            .collect();
        slides.push(Slide {
            number,
            paragraphs,
            styled_paragraphs,
            media_paths,
            shapes,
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
    Ok(Presentation {
        slides,
        media,
        slide_size,
    })
}

fn parse_slide_size(xml: &str) -> Result<Option<SlideSize>, String> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) | Ok(Event::Empty(element))
                if local_name(element.name().as_ref()) == b"sldSz" =>
            {
                let cx = attribute(&element, b"cx")?.and_then(|value| value.parse::<i64>().ok());
                let cy = attribute(&element, b"cy")?.and_then(|value| value.parse::<i64>().ok());
                return Ok(match (cx, cy) {
                    (Some(cx), Some(cy)) if cx > 0 && cy > 0 => Some(SlideSize { cx, cy }),
                    _ => None,
                });
            }
            Ok(Event::Eof) => return Ok(None),
            Err(error) => return Err(format!("Could not parse presentation XML: {error}")),
            _ => {}
        }
    }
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

fn parse_slide(
    xml: &str,
) -> Result<
    (
        Vec<String>,
        Vec<Vec<TextRun>>,
        Vec<String>,
        Vec<ShapeBuilder>,
    ),
    String,
> {
    let resolved = resolve_alternate_content(xml)?;
    let mut reader = Reader::from_str(&resolved);
    let mut paragraphs = Vec::new();
    let mut styled_paragraphs = Vec::new();
    let mut paragraph: Option<Vec<TextRun>> = None;
    let mut relation_ids = Vec::new();
    let mut shapes = Vec::new();
    let mut shape: Option<ShapeBuilder> = None;
    let mut groups: Vec<GroupTransform> = Vec::new();
    let mut in_shape_transform = false;
    let mut in_group_transform = false;
    let mut style = TextStyle::default();
    let mut in_rpr = false;
    let mut in_text = false;
    let mut in_shape_properties = false;
    let mut in_solid_fill = false;
    let mut in_outline = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => match local_name(element.name().as_ref()) {
                b"grpSp" => groups.push(GroupTransform::default()),
                b"sp" | b"pic" | b"graphicFrame" => {
                    shape = Some(ShapeBuilder {
                        is_auto_shape: local_name(element.name().as_ref()) == b"sp",
                        ..Default::default()
                    })
                }
                b"spPr" if shape.as_ref().is_some_and(|shape| shape.is_auto_shape) => {
                    in_shape_properties = true;
                }
                b"prstGeom" if in_shape_properties => {
                    if let Some(shape) = shape.as_mut() {
                        shape.preset = attribute(&element, b"prst")?;
                    }
                }
                b"ln" if in_shape_properties => {
                    in_outline = true;
                    if let Some(shape) = shape.as_mut() {
                        shape.outline_width =
                            attribute(&element, b"w")?.and_then(|width| width.parse().ok());
                    }
                }
                b"solidFill" if in_shape_properties => in_solid_fill = true,
                b"srgbClr" | b"schemeClr" if in_shape_properties && in_solid_fill => {
                    apply_shape_color(&element, shape.as_mut(), in_outline)?;
                }
                b"noFill" if in_shape_properties => {
                    if let Some(shape) = shape.as_mut() {
                        if in_outline {
                            shape.outline_color = None
                        } else {
                            shape.fill = None
                        }
                    }
                }
                b"xfrm" if shape.is_some() => in_shape_transform = true,
                b"xfrm" if !groups.is_empty() => in_group_transform = true,
                b"off" | b"ext" if in_shape_transform => {
                    apply_shape_position(&element, shape.as_mut())?
                }
                b"off" | b"ext" | b"chOff" | b"chExt" if in_group_transform => {
                    apply_group_position(&element, groups.last_mut())?
                }
                b"p" => paragraph = Some(Vec::new()),
                b"r" => style = TextStyle::default(),
                b"rPr" => {
                    in_rpr = true;
                    apply_run_property(&element, &mut style)?;
                }
                b"t" => in_text = true,
                b"srgbClr" | b"schemeClr" | b"latin" if in_rpr => {
                    apply_run_property(&element, &mut style)?
                }
                b"blip" => {
                    if let Some(id) = attribute(&element, b"embed")? {
                        relation_ids.push(id.clone());
                        if let Some(shape) = shape.as_mut() {
                            shape.relation_id = Some(id);
                        } else {
                            shapes.push(ShapeBuilder {
                                relation_id: Some(id),
                                ..Default::default()
                            });
                        }
                    }
                }
                b"br" => {
                    if let Some(paragraph) = paragraph.as_mut() {
                        paragraph.push(TextRun {
                            text: "\n".into(),
                            style: style.clone(),
                        });
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(element)) => match local_name(element.name().as_ref()) {
                b"prstGeom" if in_shape_properties => {
                    if let Some(shape) = shape.as_mut() {
                        shape.preset = attribute(&element, b"prst")?;
                    }
                }
                b"ln" if in_shape_properties => {
                    if let Some(shape) = shape.as_mut() {
                        shape.outline_width =
                            attribute(&element, b"w")?.and_then(|width| width.parse().ok());
                    }
                }
                b"srgbClr" | b"schemeClr" if in_shape_properties && in_solid_fill => {
                    apply_shape_color(&element, shape.as_mut(), in_outline)?;
                }
                b"noFill" if in_shape_properties => {
                    if let Some(shape) = shape.as_mut() {
                        if in_outline {
                            shape.outline_color = None
                        } else {
                            shape.fill = None
                        }
                    }
                }
                b"off" | b"ext" if in_shape_transform => {
                    apply_shape_position(&element, shape.as_mut())?
                }
                b"off" | b"ext" | b"chOff" | b"chExt" if in_group_transform => {
                    apply_group_position(&element, groups.last_mut())?
                }
                b"rPr" | b"srgbClr" | b"schemeClr" | b"latin"
                    if in_rpr || local_name(element.name().as_ref()) == b"rPr" =>
                {
                    apply_run_property(&element, &mut style)?
                }
                b"blip" => {
                    if let Some(id) = attribute(&element, b"embed")? {
                        relation_ids.push(id.clone());
                        if let Some(shape) = shape.as_mut() {
                            shape.relation_id = Some(id);
                        } else {
                            shapes.push(ShapeBuilder {
                                relation_id: Some(id),
                                ..Default::default()
                            });
                        }
                    }
                }
                b"br" => {
                    if let Some(paragraph) = paragraph.as_mut() {
                        paragraph.push(TextRun {
                            text: "\n".into(),
                            style: style.clone(),
                        });
                    }
                }
                _ => {}
            },
            Ok(Event::Text(text)) if in_text => {
                if let Some(paragraph) = paragraph.as_mut() {
                    let text = text
                        .unescape()
                        .map_err(|error| error.to_string())?
                        .into_owned();
                    if let Some(last) = paragraph.last_mut() {
                        if last.style == style {
                            last.text.push_str(&text);
                            continue;
                        }
                    }
                    paragraph.push(TextRun {
                        text,
                        style: style.clone(),
                    });
                }
            }
            Ok(Event::End(element)) => match local_name(element.name().as_ref()) {
                b"solidFill" => in_solid_fill = false,
                b"ln" => in_outline = false,
                b"spPr" => in_shape_properties = false,
                b"xfrm" => {
                    in_shape_transform = false;
                    in_group_transform = false;
                }
                b"grpSp" => {
                    groups.pop();
                }
                b"sp" | b"pic" | b"graphicFrame" => {
                    if let Some(mut shape) = shape.take() {
                        if let Some(bounds) = shape.bounds() {
                            let bounds = groups
                                .iter()
                                .rev()
                                .fold(bounds, |bounds, group| group.apply(bounds));
                            shape.x = Some(bounds.x);
                            shape.y = Some(bounds.y);
                            shape.cx = Some(bounds.cx);
                            shape.cy = Some(bounds.cy);
                        }
                        if !shape.paragraphs.is_empty()
                            || shape.relation_id.is_some()
                            || shape.preset.is_some()
                        {
                            shapes.push(shape);
                        }
                    }
                }
                b"t" => in_text = false,
                b"rPr" => in_rpr = false,
                b"p" => {
                    if let Some(mut runs) = paragraph.take() {
                        if let Some(first) = runs.first_mut() {
                            first.text = first.text.trim_start().into();
                        }
                        if let Some(last) = runs.last_mut() {
                            last.text = last.text.trim_end().into();
                        }
                        runs.retain(|run| !run.text.is_empty());
                        let text: String = runs.iter().map(|run| run.text.as_str()).collect();
                        if !text.is_empty() {
                            paragraphs.push(text);
                            styled_paragraphs.push(runs.clone());
                            if let Some(shape) = shape.as_mut() {
                                shape.paragraphs.push(runs);
                            } else {
                                shapes.push(ShapeBuilder {
                                    paragraphs: vec![runs],
                                    ..Default::default()
                                });
                            }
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
    Ok((paragraphs, styled_paragraphs, relation_ids, shapes))
}

fn apply_shape_color(
    element: &BytesStart<'_>,
    shape: Option<&mut ShapeBuilder>,
    in_outline: bool,
) -> Result<(), String> {
    let Some(shape) = shape else { return Ok(()) };
    let value = attribute(element, b"val")?;
    let color = if local_name(element.name().as_ref()) == b"srgbClr" {
        value.as_deref().and_then(rgb)
    } else {
        value.as_deref().and_then(scheme_color)
    };
    if in_outline {
        shape.outline_color = color
    } else {
        shape.fill = color
    }
    Ok(())
}

fn resolve_alternate_content(xml: &str) -> Result<String, String> {
    let mut reader = Reader::from_str(xml);
    let mut writer = Writer::new(Vec::new());
    loop {
        match reader.read_event() {
            Ok(Event::Start(element))
                if local_name(element.name().as_ref()) == b"AlternateContent" =>
            {
                let mut choice = None;
                let mut fallback = None;
                loop {
                    match reader.read_event() {
                        Ok(Event::Start(branch))
                            if local_name(branch.name().as_ref()) == b"Choice" =>
                        {
                            let content = read_alternate_branch(&mut reader, b"Choice")?;
                            let content = resolve_alternate_content(&content)?;
                            if choice.is_none() && has_renderable_shape(&content)? {
                                choice = Some(content);
                            }
                        }
                        Ok(Event::Start(branch))
                            if local_name(branch.name().as_ref()) == b"Fallback" =>
                        {
                            let content = read_alternate_branch(&mut reader, b"Fallback")?;
                            fallback = Some(resolve_alternate_content(&content)?);
                        }
                        Ok(Event::End(end))
                            if local_name(end.name().as_ref()) == b"AlternateContent" =>
                        {
                            break
                        }
                        Ok(Event::Eof) => return Err("Unclosed AlternateContent".into()),
                        Err(error) => return Err(format!("Could not parse slide XML: {error}")),
                        _ => {}
                    }
                }
                if let Some(content) = choice.or(fallback) {
                    writer.get_mut().extend_from_slice(content.as_bytes());
                }
            }
            Ok(Event::Eof) => break,
            Ok(event) => writer
                .write_event(event)
                .map_err(|error| error.to_string())?,
            Err(error) => return Err(format!("Could not parse slide XML: {error}")),
        }
    }
    String::from_utf8(writer.into_inner()).map_err(|error| error.to_string())
}

fn read_alternate_branch(reader: &mut Reader<&[u8]>, branch: &[u8]) -> Result<String, String> {
    let mut writer = Writer::new(Vec::new());
    let mut depth = 0;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                depth += 1;
                writer
                    .write_event(Event::Start(element))
                    .map_err(|error| error.to_string())?;
            }
            Ok(Event::End(element))
                if depth == 0 && local_name(element.name().as_ref()) == branch =>
            {
                break
            }
            Ok(Event::End(element)) => {
                depth -= 1;
                writer
                    .write_event(Event::End(element))
                    .map_err(|error| error.to_string())?;
            }
            Ok(Event::Eof) => return Err("Unclosed AlternateContent branch".into()),
            Ok(event) => writer
                .write_event(event)
                .map_err(|error| error.to_string())?,
            Err(error) => return Err(format!("Could not parse slide XML: {error}")),
        }
    }
    String::from_utf8(writer.into_inner()).map_err(|error| error.to_string())
}

fn has_renderable_shape(xml: &str) -> Result<bool, String> {
    let mut reader = Reader::from_str(xml);
    let mut stack = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let name = local_name(element.name().as_ref()).to_vec();
                if name == b"prstGeom"
                    && stack.iter().any(|part: &Vec<u8>| part == b"sp")
                    && attribute(&element, b"prst")?.is_some()
                {
                    return Ok(true);
                }
                if name == b"blip"
                    && stack.iter().any(|part: &Vec<u8>| part == b"pic")
                    && attribute(&element, b"embed")?.is_some()
                {
                    return Ok(true);
                }
                stack.push(name);
            }
            Ok(Event::Empty(element)) => {
                let name = local_name(element.name().as_ref()).to_vec();
                if name == b"prstGeom"
                    && stack.iter().any(|part| part == b"sp")
                    && attribute(&element, b"prst")?.is_some()
                {
                    return Ok(true);
                }
                if name == b"blip"
                    && stack.iter().any(|part| part == b"pic")
                    && attribute(&element, b"embed")?.is_some()
                {
                    return Ok(true);
                }
            }
            Ok(Event::Text(text))
                if stack.last().is_some_and(|part| part == b"t")
                    && stack.iter().any(|part| part == b"sp")
                    && stack.iter().any(|part| part == b"txBody")
                    && !text
                        .unescape()
                        .map_err(|error| error.to_string())?
                        .trim()
                        .is_empty() =>
            {
                return Ok(true);
            }
            Ok(Event::End(_)) => {
                stack.pop();
            }
            Ok(Event::Eof) => return Ok(false),
            Err(error) => return Err(format!("Could not parse slide XML: {error}")),
            _ => {}
        }
    }
}

fn apply_shape_position(
    element: &BytesStart<'_>,
    shape: Option<&mut ShapeBuilder>,
) -> Result<(), String> {
    if let Some(shape) = shape {
        match local_name(element.name().as_ref()) {
            b"off" => {
                shape.x = attribute(element, b"x")?.and_then(|value| value.parse().ok());
                shape.y = attribute(element, b"y")?.and_then(|value| value.parse().ok());
            }
            b"ext" => {
                shape.cx = attribute(element, b"cx")?.and_then(|value| value.parse().ok());
                shape.cy = attribute(element, b"cy")?.and_then(|value| value.parse().ok());
            }
            _ => {}
        }
    }
    Ok(())
}

fn apply_group_position(
    element: &BytesStart<'_>,
    group: Option<&mut GroupTransform>,
) -> Result<(), String> {
    let Some(group) = group else {
        return Ok(());
    };
    let x = || attribute(element, b"x").map(|value| value.and_then(|value| value.parse().ok()));
    let y = || attribute(element, b"y").map(|value| value.and_then(|value| value.parse().ok()));
    let cx = || attribute(element, b"cx").map(|value| value.and_then(|value| value.parse().ok()));
    let cy = || attribute(element, b"cy").map(|value| value.and_then(|value| value.parse().ok()));
    match local_name(element.name().as_ref()) {
        b"off" => {
            group.x = x()?;
            group.y = y()?;
        }
        b"ext" => {
            group.cx = cx()?;
            group.cy = cy()?;
        }
        b"chOff" => {
            group.child_x = x()?;
            group.child_y = y()?;
        }
        b"chExt" => {
            group.child_cx = cx()?;
            group.child_cy = cy()?;
        }
        _ => {}
    }
    Ok(())
}

fn apply_run_property(element: &BytesStart<'_>, style: &mut TextStyle) -> Result<(), String> {
    let name = element.name();
    match local_name(name.as_ref()) {
        b"rPr" => {
            style.bold = matches!(attribute(element, b"b")?.as_deref(), Some("1" | "true"));
            style.italic = matches!(attribute(element, b"i")?.as_deref(), Some("1" | "true"));
            style.underline = attribute(element, b"u")?.is_some_and(|value| value != "none");
            style.size = attribute(element, b"sz")?
                .and_then(|value| value.parse::<f32>().ok())
                .map(|value| value / 100.0);
        }
        b"srgbClr" => style.color = attribute(element, b"val")?.as_deref().and_then(rgb),
        b"schemeClr" => {
            style.color = attribute(element, b"val")?
                .as_deref()
                .and_then(scheme_color)
        }
        b"latin" => style.font_family = attribute(element, b"typeface")?,
        _ => {}
    }
    Ok(())
}

fn scheme_color(name: &str) -> Option<[u8; 3]> {
    match name {
        "dk1" | "tx1" => Some([0, 0, 0]),
        "lt1" | "bg1" => Some([255, 255, 255]),
        "dk2" | "tx2" => Some([68, 68, 68]),
        "lt2" | "bg2" => Some([238, 238, 238]),
        "accent1" => Some([68, 114, 196]),
        "accent2" => Some([237, 125, 49]),
        "accent3" => Some([165, 165, 165]),
        "accent4" => Some([255, 192, 0]),
        "accent5" => Some([91, 155, 213]),
        "accent6" => Some([112, 173, 71]),
        _ => None,
    }
}

fn parse_media_relations(xml: &str, ids: &[String]) -> Result<Vec<(String, String)>, String> {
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
                            paths.push((id, path));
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
    fn parses_run_style_and_scheme_color() {
        let xml = r#"<p:sld><a:p><a:r><a:rPr b="1" i="1" u="sng" sz="2400"><a:solidFill><a:srgbClr val="AABBCC"/></a:solidFill></a:rPr><a:t>Hello</a:t></a:r><a:r><a:rPr><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></a:rPr><a:t> world</a:t></a:r></a:p></p:sld>"#;
        let (paragraphs, styled, _, _) = parse_slide(xml).unwrap();
        assert_eq!(paragraphs, ["Hello world"]);
        let first = &styled[0][0].style;
        assert!(first.bold && first.italic && first.underline);
        assert_eq!(first.size, Some(24.0));
        assert_eq!(first.color, Some([170, 187, 204]));
        assert_eq!(styled[0][1].style.color, Some([68, 114, 196]));
    }

    #[test]
    fn reads_slide_and_shape_geometry() {
        assert_eq!(
            parse_slide_size(
                r#"<p:presentation><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#
            )
            .unwrap(),
            Some(SlideSize {
                cx: 12_192_000,
                cy: 6_858_000
            })
        );
        let xml = r#"<p:sld><p:cSld><p:spTree><p:sp><p:spPr><a:xfrm><a:off x="914400" y="1828800"/><a:ext cx="3657600" cy="914400"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:t>Wide text</a:t></a:r></a:p></p:txBody></p:sp><p:pic><p:spPr><a:xfrm><a:off x="4572000" y="1828800"/><a:ext cx="1828800" cy="1828800"/></a:xfrm></p:spPr><p:blipFill><a:blip r:embed="rId1"/></p:blipFill></p:pic></p:spTree></p:cSld></p:sld>"#;
        let (paragraphs, _, ids, shapes) = parse_slide(xml).unwrap();
        assert_eq!(paragraphs, ["Wide text"]);
        assert_eq!(ids, ["rId1"]);
        assert_eq!(
            shapes[0].bounds(),
            Some(ShapeBounds {
                x: 914_400,
                y: 1_828_800,
                cx: 3_657_600,
                cy: 914_400
            })
        );
        assert_eq!(
            shapes[1].bounds(),
            Some(ShapeBounds {
                x: 4_572_000,
                y: 1_828_800,
                cx: 1_828_800,
                cy: 1_828_800
            })
        );
        assert_eq!(shapes[1].relation_id.as_deref(), Some("rId1"));
    }

    #[test]
    fn parses_preset_shapes_fill_outline_and_text_order() {
        let xml = r#"<p:sld><p:spTree>
            <p:sp><p:spPr><a:xfrm><a:off x="100" y="200"/><a:ext cx="300" cy="400"/></a:xfrm>
                <a:prstGeom prst="roundRect"/><a:solidFill><a:srgbClr val="AABBCC"/></a:solidFill>
                <a:ln w="25400"><a:solidFill><a:schemeClr val="accent2"/></a:solidFill></a:ln>
            </p:spPr><p:txBody><a:p><a:r><a:t>Inside</a:t></a:r></a:p></p:txBody></p:sp>
            <p:sp><p:spPr><a:prstGeom prst="ellipse"/><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></p:spPr></p:sp>
        </p:spTree></p:sld>"#;
        let (paragraphs, _, _, shapes) = parse_slide(xml).unwrap();
        assert_eq!(paragraphs, ["Inside"]);
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[0].preset.as_deref(), Some("roundRect"));
        assert_eq!(shapes[0].fill, Some([170, 187, 204]));
        assert_eq!(shapes[0].outline_width, Some(25_400));
        assert_eq!(shapes[0].outline_color, Some([237, 125, 49]));
        assert_eq!(shapes[1].preset.as_deref(), Some("ellipse"));
        assert_eq!(shapes[1].fill, Some([68, 114, 196]));
    }

    #[test]
    fn applies_nested_group_transforms_and_keeps_missing_geometry_unpositioned() {
        let xml = r#"<p:sld><p:spTree>
            <p:grpSp><p:grpSpPr><a:xfrm><a:off x="100" y="200"/><a:ext cx="400" cy="400"/><a:chOff x="0" y="0"/><a:chExt cx="200" cy="200"/></a:xfrm></p:grpSpPr>
              <p:grpSp><p:grpSpPr><a:xfrm><a:off x="10" y="20"/><a:ext cx="100" cy="100"/><a:chOff x="0" y="0"/><a:chExt cx="100" cy="100"/></a:xfrm></p:grpSpPr>
                <p:sp><p:spPr><a:xfrm><a:off x="5" y="6"/><a:ext cx="20" cy="30"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:t>Nested</a:t></a:r></a:p></p:txBody></p:sp>
              </p:grpSp>
              <p:sp><p:txBody><a:p><a:r><a:t>Missing</a:t></a:r></a:p></p:txBody></p:sp>
            </p:grpSp>
        </p:spTree></p:sld>"#;
        let (_, _, _, shapes) = parse_slide(xml).unwrap();
        assert_eq!(
            shapes[0].bounds(),
            Some(ShapeBounds {
                x: 130,
                y: 252,
                cx: 40,
                cy: 60
            })
        );
        assert_eq!(shapes[1].bounds(), None);
    }

    #[test]
    fn alternate_content_uses_one_renderable_branch() {
        let xml = r#"<p:sld><p:spTree>
            <mc:AlternateContent>
              <mc:Choice Requires="p14"><p:sp><p:txBody><a:p><a:r><a:t>Choice text</a:t></a:r></a:p></p:txBody></p:sp></mc:Choice>
              <mc:Fallback><p:sp><p:txBody><a:p><a:r><a:t>Fallback text</a:t></a:r></a:p></p:txBody></p:sp></mc:Fallback>
            </mc:AlternateContent>
            <mc:AlternateContent>
              <mc:Choice Requires="a14"><p:graphicFrame><a:t>raw matrix</a:t></p:graphicFrame></mc:Choice>
              <mc:Fallback><p:pic><p:blipFill><a:blip r:embed="rId2"/></p:blipFill></p:pic></mc:Fallback>
            </mc:AlternateContent>
        </p:spTree></p:sld>"#;
        let (paragraphs, _, ids, shapes) = parse_slide(xml).unwrap();
        assert_eq!(paragraphs, ["Choice text"]);
        assert_eq!(ids, ["rId2"]);
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[0].paragraphs[0][0].text, "Choice text");
        assert_eq!(shapes[1].relation_id.as_deref(), Some("rId2"));
    }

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
        assert_eq!(
            presentation.slides[0].shapes[1].media_path.as_deref(),
            Some("ppt/media/picture.png")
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

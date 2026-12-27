use crate::core::style::{rgb, TextAlign, TextRun, TextStyle};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

pub struct TextDocument {
    pub blocks: Vec<Block>,
    pub styled_blocks: Vec<StyledBlock>,
}

pub enum Block {
    Heading { level: u8, text: String },
    Paragraph(String),
    Table(Vec<Vec<String>>),
}

pub struct StyledParagraph {
    pub runs: Vec<TextRun>,
    pub align: TextAlign,
}

pub enum StyledBlock {
    PageBreak,
    Heading {
        level: u8,
        paragraph: StyledParagraph,
    },
    Paragraph(StyledParagraph),
    List(StyledParagraph),
    Table(Vec<Vec<StyledParagraph>>),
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
    let styles = read_optional_xml(&mut archive, "word/styles.xml")?
        .map(|xml| parse_styles(&xml))
        .transpose()?
        .unwrap_or_default();
    let numbering = read_optional_xml(&mut archive, "word/numbering.xml")?
        .map(|xml| parse_numbering(&xml))
        .transpose()?
        .unwrap_or_default();
    let styled_blocks = parse_styled_blocks_with(&xml, &styles, &numbering)?;
    let blocks = styled_blocks.iter().map(plain_block).collect();
    Ok(TextDocument {
        blocks,
        styled_blocks,
    })
}

fn read_optional_xml<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
) -> Result<Option<String>, String> {
    match archive.by_name(name) {
        Ok(mut file) => {
            let mut xml = String::new();
            file.read_to_string(&mut xml)
                .map_err(|error| error.to_string())?;
            Ok(Some(xml))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn alignment(value: &str) -> TextAlign {
    match value {
        "center" => TextAlign::Center,
        "right" | "end" => TextAlign::Right,
        "both" | "distribute" => TextAlign::Justify,
        _ => TextAlign::Left,
    }
}

#[derive(Default)]
struct ParagraphStyle {
    based_on: Option<String>,
    align: Option<TextAlign>,
}

#[derive(Default)]
struct Styles {
    paragraphs: HashMap<String, ParagraphStyle>,
    default_id: Option<String>,
}

impl Styles {
    fn alignment(&self, id: Option<&str>) -> TextAlign {
        let mut current = id.or(self.default_id.as_deref());
        for _ in 0..32 {
            let Some(style) = current.and_then(|id| self.paragraphs.get(id)) else {
                break;
            };
            if let Some(align) = style.align {
                return align;
            }
            current = style.based_on.as_deref();
        }
        TextAlign::Left
    }
}

fn parse_styles(xml: &str) -> Result<Styles, String> {
    let mut reader = Reader::from_str(xml);
    let mut styles = Styles::default();
    let mut current: Option<(String, ParagraphStyle)> = None;
    let mut in_ppr = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) | Ok(Event::Empty(element)) => {
                match local_name(element.name().as_ref()) {
                    b"style" if attribute(&element, b"type")?.as_deref() == Some("paragraph") => {
                        if let Some(id) = attribute(&element, b"styleId")? {
                            if attribute(&element, b"default")?.as_deref() == Some("1") {
                                styles.default_id = Some(id.clone());
                            }
                            current = Some((id, ParagraphStyle::default()));
                        }
                    }
                    b"pPr" if current.is_some() => in_ppr = true,
                    b"basedOn" if current.is_some() => {
                        current.as_mut().unwrap().1.based_on = attribute(&element, b"val")?;
                    }
                    b"jc" if in_ppr => {
                        current.as_mut().unwrap().1.align =
                            attribute(&element, b"val")?.as_deref().map(alignment);
                    }
                    _ => {}
                }
            }
            Ok(Event::End(element)) => match local_name(element.name().as_ref()) {
                b"pPr" => in_ppr = false,
                b"style" => {
                    if let Some((id, style)) = current.take() {
                        styles.paragraphs.insert(id, style);
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(error) => return Err(format!("Could not parse DOCX styles: {error}")),
            _ => {}
        }
    }
    Ok(styles)
}

#[derive(Default, Clone)]
struct NumberLevel {
    start: usize,
    format: String,
    text: String,
}

#[derive(Default)]
struct Numbering {
    abstract_levels: HashMap<(String, usize), NumberLevel>,
    numbers: HashMap<String, String>,
}

fn parse_numbering(xml: &str) -> Result<Numbering, String> {
    let mut reader = Reader::from_str(xml);
    let mut numbering = Numbering::default();
    let mut abstract_id = None;
    let mut number_id = None;
    let mut level: Option<(usize, NumberLevel)> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) | Ok(Event::Empty(element)) => {
                match local_name(element.name().as_ref()) {
                    b"abstractNum" => abstract_id = attribute(&element, b"abstractNumId")?,
                    b"num" => number_id = attribute(&element, b"numId")?,
                    b"abstractNumId" if number_id.is_some() => {
                        if let Some(id) = attribute(&element, b"val")? {
                            numbering.numbers.insert(number_id.clone().unwrap(), id);
                        }
                    }
                    b"lvl" if abstract_id.is_some() => {
                        level = attribute(&element, b"ilvl")?
                            .and_then(|value| value.parse().ok())
                            .map(|index| {
                                (
                                    index,
                                    NumberLevel {
                                        start: 1,
                                        ..Default::default()
                                    },
                                )
                            });
                    }
                    b"start" if level.is_some() => {
                        if let Some(start) =
                            attribute(&element, b"val")?.and_then(|value| value.parse().ok())
                        {
                            level.as_mut().unwrap().1.start = start;
                        }
                    }
                    b"numFmt" if level.is_some() => {
                        level.as_mut().unwrap().1.format =
                            attribute(&element, b"val")?.unwrap_or_default();
                    }
                    b"lvlText" if level.is_some() => {
                        level.as_mut().unwrap().1.text =
                            attribute(&element, b"val")?.unwrap_or_default();
                    }
                    _ => {}
                }
            }
            Ok(Event::End(element)) => match local_name(element.name().as_ref()) {
                b"lvl" => {
                    if let (Some(id), Some((index, level))) = (&abstract_id, level.take()) {
                        numbering.abstract_levels.insert((id.clone(), index), level);
                    }
                }
                b"abstractNum" => abstract_id = None,
                b"num" => number_id = None,
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(error) => return Err(format!("Could not parse DOCX numbering: {error}")),
            _ => {}
        }
    }
    Ok(numbering)
}

fn list_prefix(
    numbering: &Numbering,
    counters: &mut HashMap<(String, usize), usize>,
    num_id: &str,
    level: usize,
) -> Option<String> {
    let abstract_id = numbering.numbers.get(num_id)?;
    let definition = numbering
        .abstract_levels
        .get(&(abstract_id.clone(), level))?;
    counters.retain(|(id, index), _| id != num_id || *index <= level);
    let value = counters
        .entry((num_id.to_owned(), level))
        .or_insert(definition.start.saturating_sub(1));
    *value += 1;
    let current_value = *value;
    let mut prefix = definition.text.clone();
    for index in 0..=level {
        let token = format!("%{}", index + 1);
        if let Some(value) = counters.get(&(num_id.to_owned(), index)) {
            let format = numbering
                .abstract_levels
                .get(&(abstract_id.clone(), index))
                .map(|level| level.format.as_str())
                .unwrap_or("decimal");
            prefix = prefix.replace(&token, &number_text(*value, format));
        }
    }
    if definition.format == "bullet"
        && prefix
            .chars()
            .any(|character| (0xe000..=0xf8ff).contains(&(character as u32)))
    {
        prefix = "•".into();
    }
    if prefix.is_empty() {
        prefix = if definition.format == "bullet" {
            "•".into()
        } else {
            format!("{}.", current_value)
        };
    }
    Some(prefix)
}

fn number_text(value: usize, format: &str) -> String {
    match format {
        "lowerLetter" | "upperLetter" => {
            let letter = ((value.saturating_sub(1) % 26) as u8 + b'a') as char;
            if format == "upperLetter" {
                letter.to_ascii_uppercase().to_string()
            } else {
                letter.to_string()
            }
        }
        _ => value.to_string(),
    }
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
struct ParagraphBuilder {
    runs: Vec<TextRun>,
    heading: Option<u8>,
    align: TextAlign,
    list: bool,
    style_id: Option<String>,
    explicit_align: Option<TextAlign>,
    num_id: Option<String>,
    level: usize,
}

impl ParagraphBuilder {
    fn push(&mut self, text: &str, style: &TextStyle) {
        if let Some(last) = self.runs.last_mut() {
            if last.style == *style {
                last.text.push_str(text);
                return;
            }
        }
        self.runs.push(TextRun {
            text: text.into(),
            style: style.clone(),
        });
    }

    fn finish(mut self) -> Option<(Option<u8>, bool, StyledParagraph)> {
        while self
            .runs
            .first()
            .is_some_and(|run| run.text.trim().is_empty())
        {
            self.runs.remove(0);
        }
        while self
            .runs
            .last()
            .is_some_and(|run| run.text.trim().is_empty())
        {
            self.runs.pop();
        }
        if let Some(first) = self.runs.first_mut() {
            first.text = first.text.trim_start().into();
        }
        if let Some(last) = self.runs.last_mut() {
            last.text = last.text.trim_end().into();
        }
        self.runs.retain(|run| !run.text.is_empty());
        for run in &mut self.runs {
            run.style.align = self.align;
        }
        if self.runs.is_empty() {
            None
        } else {
            Some((
                self.heading,
                self.list,
                StyledParagraph {
                    runs: self.runs,
                    align: self.align,
                },
            ))
        }
    }
}

#[cfg(test)]
fn parse_styled_blocks(xml: &str) -> Result<Vec<StyledBlock>, String> {
    parse_styled_blocks_with(xml, &Styles::default(), &Numbering::default())
}

fn parse_styled_blocks_with(
    xml: &str,
    styles: &Styles,
    numbering: &Numbering,
) -> Result<Vec<StyledBlock>, String> {
    let mut reader = Reader::from_str(xml);
    let mut blocks = Vec::new();
    let mut paragraph: Option<ParagraphBuilder> = None;
    let mut table: Option<Vec<Vec<StyledParagraph>>> = None;
    let mut row: Option<Vec<StyledParagraph>> = None;
    let mut cell: Option<Vec<StyledParagraph>> = None;
    let mut table_depth = 0;
    let mut table_breaks = 0;
    let mut run_style = TextStyle::default();
    let mut in_rpr = false;
    let mut in_ppr = false;
    let mut in_text = false;
    let mut counters = HashMap::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let name = element.name();
                match local_name(name.as_ref()) {
                    b"tbl" => {
                        if table_depth == 0 {
                            table = Some(Vec::new());
                        }
                        table_depth += 1;
                    }
                    b"tr" if table_depth == 1 => row = Some(Vec::new()),
                    b"tc" if table_depth == 1 => cell = Some(Vec::new()),
                    b"p" => {
                        paragraph = Some(ParagraphBuilder {
                            align: styles.alignment(None),
                            ..Default::default()
                        })
                    }
                    b"pPr" => in_ppr = true,
                    b"r" => run_style = TextStyle::default(),
                    b"rPr" => in_rpr = true,
                    b"t" => in_text = true,
                    b"tab" => push_control(&mut paragraph, &run_style, '\t'),
                    b"br" if attribute(&element, b"type")?.as_deref() == Some("page") => {
                        if table_depth > 0 {
                            table_breaks += 1;
                        } else {
                            push_page_break(&mut paragraph, &mut blocks);
                        }
                    }
                    b"br" | b"cr" => push_control(&mut paragraph, &run_style, '\n'),
                    b"lastRenderedPageBreak" => {
                        if table_depth > 0 {
                            table_breaks += 1;
                        } else {
                            push_page_break(&mut paragraph, &mut blocks);
                        }
                    }
                    _ => apply_property(
                        &element,
                        in_rpr,
                        in_ppr,
                        &mut paragraph,
                        &mut run_style,
                        styles,
                    )?,
                }
            }
            Ok(Event::Empty(element)) => {
                let name = element.name();
                match local_name(name.as_ref()) {
                    b"tab" => push_control(&mut paragraph, &run_style, '\t'),
                    b"br" if attribute(&element, b"type")?.as_deref() == Some("page") => {
                        if table_depth > 0 {
                            table_breaks += 1;
                        } else {
                            push_page_break(&mut paragraph, &mut blocks);
                        }
                    }
                    b"br" | b"cr" => push_control(&mut paragraph, &run_style, '\n'),
                    b"lastRenderedPageBreak" => {
                        if table_depth > 0 {
                            table_breaks += 1;
                        } else {
                            push_page_break(&mut paragraph, &mut blocks);
                        }
                    }
                    _ => apply_property(
                        &element,
                        in_rpr,
                        in_ppr,
                        &mut paragraph,
                        &mut run_style,
                        styles,
                    )?,
                }
            }
            Ok(Event::Text(text)) if in_text => {
                if let Some(paragraph) = paragraph.as_mut() {
                    paragraph.push(
                        &text.unescape().map_err(|error| error.to_string())?,
                        &run_style,
                    );
                }
            }
            Ok(Event::End(element)) => match local_name(element.name().as_ref()) {
                b"t" => in_text = false,
                b"rPr" => in_rpr = false,
                b"pPr" => in_ppr = false,
                b"p" => {
                    if let Some(builder) = paragraph.as_mut() {
                        if let Some(id) = builder.num_id.as_deref() {
                            if let Some(prefix) =
                                list_prefix(numbering, &mut counters, id, builder.level)
                            {
                                let text: String =
                                    builder.runs.iter().map(|run| run.text.as_str()).collect();
                                if !has_list_prefix(text.trim_start()) {
                                    builder.runs.insert(
                                        0,
                                        TextRun {
                                            text: format!("{prefix} "),
                                            style: TextStyle::default(),
                                        },
                                    );
                                }
                            }
                        }
                    }
                    if let Some((heading, list, styled)) =
                        paragraph.take().and_then(ParagraphBuilder::finish)
                    {
                        if let Some(cell) = cell.as_mut() {
                            cell.push(styled);
                        } else if table_depth == 0 {
                            blocks.push(styled_block(heading, list, styled));
                        }
                    }
                }
                b"tc" if table_depth == 1 => {
                    if let (Some(row), Some(paragraphs)) = (row.as_mut(), cell.take()) {
                        let mut runs = Vec::new();
                        for (index, paragraph) in paragraphs.into_iter().enumerate() {
                            if index > 0 {
                                runs.push(TextRun {
                                    text: "\n".into(),
                                    style: TextStyle::default(),
                                });
                            }
                            runs.extend(paragraph.runs);
                        }
                        row.push(StyledParagraph {
                            runs,
                            align: TextAlign::Left,
                        });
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
                                blocks.push(StyledBlock::Table(table));
                            }
                        }
                        blocks.extend((0..table_breaks).map(|_| StyledBlock::PageBreak));
                        table_breaks = 0;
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

fn has_list_prefix(text: &str) -> bool {
    if ['•', '◦', '▪', '-', '*']
        .iter()
        .any(|marker| text.starts_with(*marker))
    {
        return true;
    }
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && matches!(text.as_bytes().get(digits), Some(b'.' | b')'))
}

fn styled_block(heading: Option<u8>, list: bool, paragraph: StyledParagraph) -> StyledBlock {
    match heading {
        Some(level) => StyledBlock::Heading { level, paragraph },
        None if list => StyledBlock::List(paragraph),
        None => StyledBlock::Paragraph(paragraph),
    }
}

fn push_page_break(paragraph: &mut Option<ParagraphBuilder>, blocks: &mut Vec<StyledBlock>) {
    if let Some(builder) = paragraph.as_mut() {
        let next = ParagraphBuilder {
            heading: builder.heading,
            align: builder.align,
            list: builder.list,
            style_id: builder.style_id.clone(),
            explicit_align: builder.explicit_align,
            num_id: builder.num_id.clone(),
            level: builder.level,
            ..Default::default()
        };
        if let Some((heading, list, styled)) = std::mem::replace(builder, next).finish() {
            blocks.push(styled_block(heading, list, styled));
        }
    }
    blocks.push(StyledBlock::PageBreak);
}

fn push_control(paragraph: &mut Option<ParagraphBuilder>, style: &TextStyle, character: char) {
    if let Some(paragraph) = paragraph.as_mut() {
        paragraph.push(&character.to_string(), style);
    }
}

fn apply_property(
    element: &BytesStart<'_>,
    in_rpr: bool,
    in_ppr: bool,
    paragraph: &mut Option<ParagraphBuilder>,
    style: &mut TextStyle,
    styles: &Styles,
) -> Result<(), String> {
    let name = element.name();
    let name = local_name(name.as_ref());
    if in_ppr {
        if let Some(paragraph) = paragraph.as_mut() {
            match name {
                b"pStyle" => {
                    paragraph.style_id = attribute(element, b"val")?;
                    paragraph.heading = paragraph.style_id.as_deref().and_then(heading_level);
                    if paragraph.explicit_align.is_none() {
                        paragraph.align = styles.alignment(paragraph.style_id.as_deref());
                    }
                }
                b"outlineLvl" => {
                    paragraph.heading = attribute(element, b"val")?
                        .and_then(|value| value.parse::<u8>().ok())
                        .and_then(|value| value.checked_add(1))
                }
                b"jc" => {
                    paragraph.explicit_align =
                        attribute(element, b"val")?.as_deref().map(alignment);
                    paragraph.align = paragraph.explicit_align.unwrap_or(TextAlign::Left);
                }
                b"numPr" => paragraph.list = true,
                b"numId" => paragraph.num_id = attribute(element, b"val")?,
                b"ilvl" => {
                    paragraph.level = attribute(element, b"val")?
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(0)
                }
                _ => {}
            }
        }
    }
    if in_rpr {
        let val = attribute(element, b"val")?;
        match name {
            b"b" => style.bold = !matches!(val.as_deref(), Some("0" | "false" | "off")),
            b"i" => style.italic = !matches!(val.as_deref(), Some("0" | "false" | "off")),
            b"u" => {
                style.underline = !matches!(val.as_deref(), Some("none" | "0" | "false" | "off"))
            }
            b"color" => style.color = val.as_deref().and_then(rgb),
            b"highlight" => style.bg_color = val.as_deref().and_then(highlight_color),
            b"shd" => style.bg_color = attribute(element, b"fill")?.as_deref().and_then(rgb),
            b"sz" => {
                style.size = val
                    .and_then(|value| value.parse::<f32>().ok())
                    .map(|value| value / 2.0)
            }
            b"rFonts" => {
                style.font_family = attribute(element, b"ascii")?.or(attribute(element, b"hAnsi")?)
            }
            _ => {}
        }
    }
    Ok(())
}

fn highlight_color(name: &str) -> Option<[u8; 3]> {
    match name {
        "yellow" => Some([255, 255, 0]),
        "green" => Some([0, 255, 0]),
        "cyan" => Some([0, 255, 255]),
        "magenta" => Some([255, 0, 255]),
        "blue" => Some([0, 0, 255]),
        "red" => Some([255, 0, 0]),
        "darkBlue" => Some([0, 0, 128]),
        "darkCyan" => Some([0, 128, 128]),
        "darkGreen" => Some([0, 128, 0]),
        "darkMagenta" => Some([128, 0, 128]),
        "darkRed" => Some([128, 0, 0]),
        "darkYellow" => Some([128, 128, 0]),
        "lightGray" => Some([192, 192, 192]),
        "darkGray" => Some([128, 128, 128]),
        "black" => Some([0, 0, 0]),
        "white" => Some([255, 255, 255]),
        _ => None,
    }
}

fn paragraph_text(paragraph: &StyledParagraph) -> String {
    paragraph.runs.iter().map(|run| run.text.as_str()).collect()
}

fn plain_block(block: &StyledBlock) -> Block {
    match block {
        StyledBlock::PageBreak => Block::Paragraph(String::new()),
        StyledBlock::Heading { level, paragraph } => Block::Heading {
            level: *level,
            text: paragraph_text(paragraph),
        },
        StyledBlock::Paragraph(paragraph) | StyledBlock::List(paragraph) => {
            Block::Paragraph(paragraph_text(paragraph))
        }
        StyledBlock::Table(rows) => Block::Table(
            rows.iter()
                .map(|row| row.iter().map(paragraph_text).collect())
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_explicit_page_breaks_between_text_runs() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Before</w:t><w:br w:type="page"/><w:t>After</w:t><w:lastRenderedPageBreak/><w:t>End</w:t></w:r></w:p></w:body></w:document>"#;
        let blocks = parse_styled_blocks(xml).unwrap();
        assert_eq!(blocks.len(), 5);
        assert!(
            matches!(&blocks[0], StyledBlock::Paragraph(paragraph) if paragraph.runs[0].text == "Before")
        );
        assert!(matches!(&blocks[1], StyledBlock::PageBreak));
        assert!(
            matches!(&blocks[2], StyledBlock::Paragraph(paragraph) if paragraph.runs[0].text == "After")
        );
        assert!(matches!(&blocks[3], StyledBlock::PageBreak));
        assert!(
            matches!(&blocks[4], StyledBlock::Paragraph(paragraph) if paragraph.runs[0].text == "End")
        );
    }

    #[test]
    fn parses_run_and_paragraph_styles() {
        let xml = r#"<w:document><w:body><w:p><w:pPr><w:pStyle w:val="Heading2"/><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/><w:i/><w:u w:val="single"/><w:color w:val="A0B1C2"/><w:highlight w:val="yellow"/><w:sz w:val="32"/><w:rFonts w:ascii="Calibri"/></w:rPr><w:t>Xin chào</w:t></w:r></w:p></w:body></w:document>"#;
        let blocks = parse_styled_blocks(xml).unwrap();
        let StyledBlock::Heading { level, paragraph } = &blocks[0] else {
            panic!()
        };
        assert_eq!(*level, 2);
        assert_eq!(paragraph.align, TextAlign::Center);
        assert_eq!(paragraph.runs[0].style.color, Some([160, 177, 194]));
        assert_eq!(paragraph.runs[0].style.bg_color, Some([255, 255, 0]));
        assert_eq!(paragraph.runs[0].style.size, Some(16.0));
        assert!(
            paragraph.runs[0].style.bold
                && paragraph.runs[0].style.italic
                && paragraph.runs[0].style.underline
        );
        assert_eq!(
            paragraph.runs[0].style.font_family.as_deref(),
            Some("Calibri")
        );
        let shaded = parse_styled_blocks(r#"<w:document><w:body><w:p><w:r><w:rPr><w:b w:val="off"/><w:shd w:fill="102030"/></w:rPr><w:t>Shade</w:t></w:r></w:p></w:body></w:document>"#).unwrap();
        let StyledBlock::Paragraph(paragraph) = &shaded[0] else {
            panic!()
        };
        assert!(!paragraph.runs[0].style.bold);
        assert_eq!(paragraph.runs[0].style.bg_color, Some([16, 32, 48]));

        let list = parse_styled_blocks(r#"<w:document><w:body><w:p><w:pPr><w:numPr/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>Item</w:t></w:r></w:p></w:body></w:document>"#).unwrap();
        let StyledBlock::List(paragraph) = &list[0] else {
            panic!()
        };
        assert_eq!(paragraph.align, TextAlign::Left);
        assert_eq!(paragraph.runs[0].text, "Item");
        assert!(paragraph.runs[0].style.italic);
    }

    #[test]
    fn inherits_style_alignment_and_keeps_direct_alignment() {
        let styles = parse_styles(r#"<w:styles>
            <w:style w:type="paragraph" w:styleId="Base"><w:pPr><w:jc w:val="right"/></w:pPr></w:style>
            <w:style w:type="paragraph" w:styleId="Heading2"><w:basedOn w:val="Base"/></w:style>
        </w:styles>"#).unwrap();
        let xml = r#"<w:document><w:body>
            <w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Inherited</w:t></w:r></w:p>
            <w:p><w:pPr><w:pStyle w:val="Heading2"/><w:jc w:val="center"/></w:pPr><w:r><w:t>Direct</w:t></w:r></w:p>
            <w:p><w:r><w:t>Default</w:t></w:r></w:p>
        </w:body></w:document>"#;
        let blocks = parse_styled_blocks_with(xml, &styles, &Numbering::default()).unwrap();
        assert!(
            matches!(&blocks[0], StyledBlock::Heading { paragraph, .. } if paragraph.align == TextAlign::Right)
        );
        assert!(
            matches!(&blocks[1], StyledBlock::Heading { paragraph, .. } if paragraph.align == TextAlign::Center)
        );
        assert!(
            matches!(&blocks[2], StyledBlock::Paragraph(paragraph) if paragraph.align == TextAlign::Left)
        );
    }

    #[test]
    fn renders_numbered_and_bullet_list_prefixes_without_duplicates() {
        let numbering = parse_numbering(r#"<w:numbering>
            <w:abstractNum w:abstractNumId="4">
                <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>
                <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="&#xF0B7;"/></w:lvl>
            </w:abstractNum>
            <w:num w:numId="7"><w:abstractNumId w:val="4"/></w:num>
        </w:numbering>"#).unwrap();
        let xml = r#"<w:document><w:body>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>First</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>2. Already numbered</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>Bullet</w:t></w:r></w:p>
        </w:body></w:document>"#;
        let blocks = parse_styled_blocks_with(xml, &Styles::default(), &numbering).unwrap();
        let texts: Vec<_> = blocks
            .iter()
            .map(plain_block)
            .map(|block| match block {
                Block::Paragraph(text) => text,
                _ => panic!(),
            })
            .collect();
        assert_eq!(texts, ["1. First", "2. Already numbered", "• Bullet"]);
        assert!(blocks.iter().all(|block| matches!(block, StyledBlock::List(paragraph) if paragraph.align == TextAlign::Left)));
    }

    #[test]
    fn preserves_headings_paragraphs_and_table_cells() {
        let xml = r#"<w:document><w:body><w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Tiếng Việt &amp; Rust</w:t></w:r></w:p><w:p><w:r><w:t>First</w:t><w:tab/><w:t>line</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p><w:p><w:r><w:t>C</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let blocks: Vec<_> = parse_styled_blocks(xml)
            .unwrap()
            .iter()
            .map(plain_block)
            .collect();
        assert!(
            matches!(&blocks[0], Block::Heading { level: 2, text } if text == "Tiếng Việt & Rust")
        );
        assert!(matches!(&blocks[1], Block::Paragraph(text) if text == "First\tline"));
        assert!(
            matches!(&blocks[2], Block::Table(rows) if rows == &vec![vec!["A".to_owned(), "B\nC".to_owned()]])
        );
    }
}

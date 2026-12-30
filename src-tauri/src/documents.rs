//! Pure-Rust document text extraction for PDF, DOCX, legacy DOC, and plain-text/Markdown files.

use pdf_oxide::PdfDocument;
use pdf_oxide::converters::ConversionOptions;
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read};
use std::path::Path;

pub const MAX_DOCUMENT_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_EXTRACTED_CHARS: usize = 60_000;
const MAX_PDF_PAGES: usize = 60;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParsedDocument {
    pub file_name: String,
    pub extension: String,
    pub text: String,
    pub page_count: Option<usize>,
    pub word_count: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentKind {
    PlainText,
    Pdf,
    Docx,
    Doc,
}

pub fn classify_document_extension(ext: &str) -> Option<DocumentKind> {
    match ext
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase()
        .as_str()
    {
        "txt" | "md" | "markdown" | "json" | "csv" | "log" | "rs" | "py" | "ts" | "js" | "jsx"
        | "tsx" | "cpp" | "cc" | "c" | "h" | "hpp" | "java" | "go" | "cs" | "sql" | "yaml"
        | "yml" | "toml" | "sh" | "rtf" => Some(DocumentKind::PlainText),
        "pdf" => Some(DocumentKind::Pdf),
        "docx" => Some(DocumentKind::Docx),
        "doc" => Some(DocumentKind::Doc),
        _ => None,
    }
}

pub fn normalize_extracted_text(raw: &str) -> (String, usize, bool) {
    let unified = raw
        .trim_start_matches('\u{FEFF}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    let mut cleaned = String::with_capacity(unified.len().min(MAX_EXTRACTED_CHARS));
    let mut blank_run = 0usize;
    let mut char_count = 0usize;
    let mut truncated = false;

    for line in unified.lines() {
        let trimmed_end = line.trim_end();
        if trimmed_end.is_empty() {
            blank_run += 1;
            if blank_run > 1 || cleaned.is_empty() {
                continue;
            }
        } else {
            blank_run = 0;
        }

        let addition = trimmed_end.chars().count() + usize::from(!cleaned.is_empty());
        if char_count + addition > MAX_EXTRACTED_CHARS {
            let remaining = MAX_EXTRACTED_CHARS.saturating_sub(char_count);
            if !cleaned.is_empty() && remaining > 1 {
                cleaned.push('\n');
                for ch in trimmed_end.chars().take(remaining - 1) {
                    cleaned.push(ch);
                }
            }
            truncated = true;
            break;
        }

        if !cleaned.is_empty() {
            cleaned.push('\n');
        }
        cleaned.push_str(trimmed_end);
        char_count += addition;
    }

    let final_text = cleaned.trim().to_string();
    let word_count = final_text.split_whitespace().count();
    (final_text, word_count, truncated)
}

fn finish_parsed(
    file_name: &str,
    ext: &str,
    raw: String,
    page_count: Option<usize>,
) -> Result<ParsedDocument, String> {
    let (text, word_count, truncated) = normalize_extracted_text(&raw);
    if text.is_empty() {
        return Err(format!("No readable text was found inside `{file_name}`"));
    }
    Ok(ParsedDocument {
        file_name: file_name.to_string(),
        extension: ext.to_string(),
        text,
        page_count,
        word_count,
        truncated,
    })
}

fn extract_pdf_text(file_name: &str, bytes: &[u8]) -> Result<(String, Option<usize>), String> {
    let doc = PdfDocument::from_bytes(bytes.to_vec())
        .map_err(|e| format!("Failed parsing PDF `{file_name}`: {e}"))?;
    let total_pages = doc
        .page_count()
        .map_err(|e| format!("Failed counting pages in `{file_name}`: {e}"))?;
    if total_pages == 0 {
        return Err(format!("PDF `{file_name}` has 0 pages"));
    }

    let opts = ConversionOptions {
        detect_headings: true,
        extract_tables: true,
        ..Default::default()
    };
    let page_limit = total_pages.min(MAX_PDF_PAGES);
    let mut combined = String::new();
    let mut first_err: Option<String> = None;

    for idx in 0..page_limit {
        let md = doc.to_markdown(idx, &opts);
        let page_text = match md {
            Ok(ref text) if !text.trim().is_empty() => Ok(text.clone()),
            Ok(_) | Err(_) => doc.extract_text(idx),
        };
        match page_text {
            Ok(txt) if !txt.trim().is_empty() => {
                if !combined.is_empty() {
                    combined.push_str("\n\n");
                }
                combined.push_str(txt.trim());
            }
            Err(e) if first_err.is_none() => {
                first_err = Some(e.to_string());
            }
            _ => {}
        }
        if combined.len() >= MAX_EXTRACTED_CHARS * 2 {
            break;
        }
    }

    if combined.trim().is_empty() {
        return Err(match first_err {
            Some(err) => format!("Could not read text from `{file_name}`: {err}"),
            None => format!(
                "No selectable text found in `{file_name}` (scanned image PDFs need screenshots or pasted text)"
            ),
        });
    }
    Ok((combined, Some(total_pages)))
}

fn extract_docx_text(file_name: &str, bytes: &[u8]) -> Result<String, String> {
    let text = docx_lite::extract_text_from_bytes(bytes)
        .map_err(|e| format!("Failed parsing DOCX `{file_name}`: {e}"))?;
    if text.trim().is_empty() {
        return Err(format!("DOCX file `{file_name}` has no readable text"));
    }
    Ok(text)
}

/// Decodes readable paragraphs from legacy binary `.doc` OLE/CFB containers (`WordDocument` stream).
fn extract_legacy_doc_text(file_name: &str, bytes: &[u8]) -> Result<String, String> {
    if bytes.starts_with(b"PK\x03\x04") {
        return extract_docx_text(file_name, bytes);
    }
    if bytes.starts_with(b"%PDF-") {
        return extract_pdf_text(file_name, bytes).map(|(txt, _)| txt);
    }

    let mut comp = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|_| {
        format!("`{file_name}` is not a valid Word .doc container (try saving as .docx or .pdf)")
    })?;

    let stream_path = if comp.exists("WordDocument") {
        "WordDocument"
    } else if comp.exists("/WordDocument") {
        "/WordDocument"
    } else {
        return Err(format!(
            "`{file_name}` does not contain a WordDocument stream (try saving as .docx or .pdf)"
        ));
    };

    let mut word_bytes = Vec::new();
    comp.open_stream(stream_path)
        .and_then(|mut s| s.read_to_end(&mut word_bytes))
        .map_err(|e| format!("Failed reading Word stream in `{file_name}`: {e}"))?;

    if word_bytes.len() < 64 {
        return Err(format!(
            "Legacy `.doc` stream in `{file_name}` is too small"
        ));
    }

    // FIB starts with wIdent (0xA5EC LE) and flags at byte offset 10 (bit 0x0100 = fEncrypted).
    let w_ident = u16::from_le_bytes([word_bytes[0], word_bytes[1]]);
    if w_ident == 0xA5EC {
        let flags = u16::from_le_bytes([word_bytes[10], word_bytes[11]]);
        if (flags & 0x0100) != 0 {
            return Err(format!(
                "`{file_name}` is password-protected/encrypted. Save it as .docx or .pdf first."
            ));
        }
    }

    let fc_min = u32::from_le_bytes([
        word_bytes[24],
        word_bytes[25],
        word_bytes[26],
        word_bytes[27],
    ]) as usize;
    let fc_mac = u32::from_le_bytes([
        word_bytes[28],
        word_bytes[29],
        word_bytes[30],
        word_bytes[31],
    ]) as usize;
    let slice =
        if w_ident == 0xA5EC && fc_min < fc_mac && fc_mac <= word_bytes.len() && fc_min >= 64 {
            &word_bytes[fc_min..fc_mac]
        } else {
            let start = word_bytes.len().min(512);
            &word_bytes[start..]
        };

    let extracted = decode_legacy_word_slice(slice);
    if extracted.trim().is_empty() {
        return Err(format!(
            "Could not extract clean text from legacy binary `{file_name}`. Re-save it as .docx or .pdf."
        ));
    }
    Ok(extracted)
}

fn decode_legacy_word_slice(slice: &[u8]) -> String {
    // Check whether the slice predominantly carries UTF-16LE characters (common in Word 2000+ .doc).
    let zero_high_bytes = slice
        .as_chunks::<2>()
        .0
        .iter()
        .take(512)
        .filter(|pair| {
            pair[1] == 0 && (pair[0] >= 0x20 || matches!(pair[0], b'\r' | b'\n' | b'\t'))
        })
        .count();
    let sample_pairs = (slice.len() / 2).clamp(1, 512);
    let looks_utf16 = zero_high_bytes * 4 >= sample_pairs;

    let mut out = String::new();
    let mut in_field_code = false;

    let push_word_char = |out: &mut String, ch: char, in_field: &mut bool| match ch {
        '\u{0013}' => *in_field = true,
        '\u{0014}' => *in_field = false,
        '\u{0015}' => *in_field = false,
        _ if *in_field => {}
        '\r' | '\u{000B}' | '\u{0007}' => out.push('\n'),
        '\n' | '\t' => out.push(ch),
        '\u{000C}' => out.push_str("\n\n"),
        c if !c.is_control() => out.push(c),
        _ => {}
    };

    if looks_utf16 {
        let mut units = Vec::with_capacity(slice.len() / 2);
        for pair in slice.as_chunks::<2>().0 {
            units.push(u16::from_le_bytes([pair[0], pair[1]]));
        }
        for ch in std::char::decode_utf16(units).flatten() {
            push_word_char(&mut out, ch, &mut in_field_code);
        }
    } else {
        let mut run = String::new();
        for &b in slice {
            let ch = match b {
                b'\r' | 0x0B | 0x07 => '\n',
                b'\n' | b'\t' => b as char,
                0x20..=0x7E => b as char,
                0x91 | 0x92 => '\'',
                0x93 | 0x94 => '"',
                0x95 => '*',
                0x96 | 0x97 => '-',
                0xA0 => ' ',
                0x13..=0x15 => b as char,
                _ => {
                    if run.chars().count() >= 4 {
                        for c in run.chars() {
                            push_word_char(&mut out, c, &mut in_field_code);
                        }
                    }
                    run.clear();
                    continue;
                }
            };
            run.push(ch);
        }
        if run.chars().count() >= 4 {
            for c in run.chars() {
                push_word_char(&mut out, c, &mut in_field_code);
            }
        }
    }

    out
}

pub fn parse_document_bytes(file_name: &str, bytes: &[u8]) -> Result<ParsedDocument, String> {
    if bytes.is_empty() {
        return Err(format!("File `{file_name}` is empty"));
    }
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err(format!(
            "File `{file_name}` exceeds {} MB limit",
            MAX_DOCUMENT_BYTES / (1024 * 1024)
        ));
    }

    let ext = Path::new(file_name)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let kind = classify_document_extension(&ext).ok_or_else(|| {
        format!("Unsupported file `.{ext}` (supported: PDF, DOCX, DOC, TXT, MD, and code files)")
    })?;

    match kind {
        DocumentKind::PlainText => {
            let text = std::str::from_utf8(bytes)
                .map(|s| s.to_string())
                .map_err(|_| format!("`{file_name}` is not valid UTF-8 text"))?;
            finish_parsed(file_name, &ext, text, None)
        }
        DocumentKind::Pdf => {
            let (text, pages) = extract_pdf_text(file_name, bytes)?;
            finish_parsed(file_name, &ext, text, pages)
        }
        DocumentKind::Docx => {
            let text = extract_docx_text(file_name, bytes)?;
            finish_parsed(file_name, &ext, text, None)
        }
        DocumentKind::Doc => {
            let text = extract_legacy_doc_text(file_name, bytes)?;
            finish_parsed(file_name, &ext, text, None)
        }
    }
}

pub fn parse_document_path(path: &Path) -> Result<ParsedDocument, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Failed inspecting file {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err("Selected path is not a regular file".to_string());
    }
    if meta.len() > MAX_DOCUMENT_BYTES as u64 {
        return Err(format!(
            "File exceeds {} MB limit",
            MAX_DOCUMENT_BYTES / (1024 * 1024)
        ));
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("document");
    let bytes =
        std::fs::read(path).map_err(|e| format!("Failed reading file `{file_name}`: {e}"))?;
    parse_document_bytes(file_name, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn normalizes_and_parses_markdown_and_rejects_unknown_extensions() {
        let parsed = parse_document_bytes(
            "resume.md",
            b"\xEF\xBB\xBF# Experience\r\n\r\n\r\nBuilt Rust services.\r\n",
        )
        .expect("parse utf8 markdown");
        assert_eq!(parsed.extension, "md");
        assert_eq!(parsed.text, "# Experience\n\nBuilt Rust services.");
        assert!(parsed.word_count >= 4);

        assert!(parse_document_bytes("photo.png", b"abc").is_err());
    }

    #[test]
    fn parses_pdf_text_and_pages() {
        let mut builder = pdf_oxide::writer::DocumentBuilder::new();
        builder
            .page(pdf_oxide::writer::PageSize::Letter)
            .at(72.0, 720.0)
            .heading(1, "Principal Rust Engineer")
            .paragraph("Built sub-second WebSocket pipelines at 50k RPS.")
            .done();
        let bytes = builder.build().expect("build pdf fixture");

        let parsed = parse_document_bytes("resume.pdf", &bytes).expect("parse pdf");
        assert_eq!(parsed.extension, "pdf");
        assert_eq!(parsed.page_count, Some(1));
        assert!(parsed.text.contains("Principal Rust Engineer"));
        assert!(parsed.text.contains("50k RPS"));
    }

    #[test]
    fn parses_legacy_doc_cfb_word_stream() {
        let mut comp = cfb::OpenOptions::new()
            .create_with(Cursor::new(Vec::new()))
            .expect("create cfb");
        {
            let mut stream = comp.create_stream("WordDocument").expect("create stream");
            let mut buf = vec![0u8; 64];
            // FIB magic 0xA5EC LE
            buf[0] = 0xEC;
            buf[1] = 0xA5;
            let text: Vec<u16> = "Senior Systems Engineer at OpenCluely\rBuilt low latency audio"
                .encode_utf16()
                .collect();
            let fc_min = buf.len() as u32;
            buf[24..28].copy_from_slice(&fc_min.to_le_bytes());
            for u in text {
                buf.extend_from_slice(&u.to_le_bytes());
            }
            let fc_mac = buf.len() as u32;
            buf[28..32].copy_from_slice(&fc_mac.to_le_bytes());
            stream.write_all(&buf).expect("write stream");
        }
        let raw_doc = comp.into_inner().into_inner();
        let parsed = parse_document_bytes("old_resume.doc", &raw_doc).expect("parse .doc");
        assert!(
            parsed
                .text
                .contains("Senior Systems Engineer at OpenCluely")
        );
        assert!(parsed.text.contains("Built low latency audio"));
    }
}

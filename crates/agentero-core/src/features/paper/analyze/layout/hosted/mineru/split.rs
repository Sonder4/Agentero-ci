//! Prepare bounded PDF inputs for the MinerU cloud API.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::AppError;

// https://mineru.net/apiManage/docs specifies 200 pages and 200 MB per file.
const MAX_PAGES: usize = 200;
const MAX_BYTES: usize = 190 * 1024 * 1024;

pub(super) struct PdfPart {
    pub bytes: Vec<u8>,
    pub page_count: Option<usize>,
}

/// Short documents keep their original bytes, including PDFs lopdf cannot read.
pub(super) fn split(pdf: Vec<u8>, cancelled: &AtomicBool) -> Result<Vec<PdfPart>, AppError> {
    split_with_limits(pdf, cancelled, MAX_PAGES, MAX_BYTES)
}

/// `split` with explicit limits so tests can reach the size paths without
/// building 190 MB fixtures.
fn split_with_limits(
    pdf: Vec<u8>,
    cancelled: &AtomicBool,
    max_pages: usize,
    max_bytes: usize,
) -> Result<Vec<PdfPart>, AppError> {
    let document = match lopdf::Document::load_mem(&pdf) {
        Ok(document) => document,
        Err(_) if pdf.len() <= max_bytes => {
            return Ok(vec![PdfPart {
                bytes: pdf,
                page_count: None,
            }]);
        }
        Err(error) => {
            return Err(AppError::message(format!(
                "MinerU could not split the oversized PDF: {error}"
            )));
        }
    };
    let total = document.get_pages().len();
    if total <= max_pages && pdf.len() <= max_bytes {
        return Ok(vec![PdfPart {
            bytes: pdf,
            page_count: None,
        }]);
    }
    if total == 0 || document.is_encrypted() {
        return Err(AppError::message(
            "MinerU cannot split this PDF; it has no readable pages or is encrypted",
        ));
    }
    drop(pdf);

    let mut ranges = VecDeque::new();
    for start in (1..=total).step_by(max_pages) {
        ranges.push_back((start, (start + max_pages - 1).min(total)));
    }
    let mut parts = Vec::new();
    while let Some((start, end)) = ranges.pop_front() {
        if cancelled.load(Ordering::Relaxed) {
            return Err(AppError::message(super::CANCELLED_MESSAGE));
        }
        let mut part = document.clone();
        let remove: Vec<u32> = (1..=total)
            .filter(|page| *page < start || *page > end)
            .map(|page| page as u32)
            .collect();
        part.delete_pages(&remove);
        part.prune_objects();
        let expected = end - start + 1;
        if part.get_pages().len() != expected {
            return Err(AppError::message(format!(
                "MinerU could not split PDF pages {start}-{end} correctly"
            )));
        }
        let mut bytes = Vec::new();
        part.save_to(&mut bytes).map_err(|error| {
            AppError::message(format!(
                "MinerU could not save PDF pages {start}-{end}: {error}"
            ))
        })?;
        if bytes.len() > max_bytes {
            if start == end {
                return Err(AppError::message(format!(
                    "MinerU PDF page {start} exceeds the upload size limit"
                )));
            }
            let middle = start + (end - start) / 2;
            ranges.push_front((middle + 1, end));
            ranges.push_front((start, middle));
            continue;
        }
        parts.push(PdfPart {
            bytes,
            page_count: Some(expected),
        });
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{dictionary, Document, Object, Stream};

    fn pdf_fixture(count: usize) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let mut kids = Vec::new();
        for page in 1..=count {
            let content = doc.add_object(Stream::new(
                dictionary! {},
                format!("% page {page}\n").into_bytes(),
            ));
            let page_id = doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages_id, "Contents" => content,
            });
            kids.push(Object::Reference(page_id));
        }
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => kids, "Count" => count as i64,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
                "Resources" => dictionary! {},
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn splits_pages_in_order_and_preserves_short_inputs() {
        let short = pdf_fixture(200);
        let cancelled = AtomicBool::new(false);
        let short_parts = split(short.clone(), &cancelled).unwrap();
        assert_eq!(short_parts.len(), 1);
        assert_eq!(short_parts[0].bytes, short);
        assert_eq!(short_parts[0].page_count, None);

        let parts = split(pdf_fixture(401), &cancelled).unwrap();
        assert_eq!(
            parts
                .iter()
                .map(|p| p.page_count.unwrap())
                .collect::<Vec<_>>(),
            vec![200, 200, 1]
        );
        let mut expected = 1usize;
        for part in parts {
            let doc = Document::load_mem(&part.bytes).unwrap();
            for (_, page_id) in doc.get_pages() {
                let content = doc.get_page_content(page_id).unwrap();
                assert_eq!(content, format!("% page {expected}\n\n").as_bytes());
                expected += 1;
            }
        }
        assert_eq!(expected, 402);
    }

    fn page_numbers(parts: &[PdfPart]) -> Vec<usize> {
        let mut pages = Vec::new();
        for part in parts {
            let doc = Document::load_mem(&part.bytes).unwrap();
            for (_, page_id) in doc.get_pages() {
                let content = String::from_utf8(doc.get_page_content(page_id).unwrap()).unwrap();
                let number = content
                    .trim()
                    .strip_prefix("% page ")
                    .and_then(|n| n.parse().ok())
                    .expect("fixture page marker");
                pages.push(number);
            }
        }
        pages
    }

    #[test]
    fn oversized_parts_are_halved_in_page_order() {
        let cancelled = AtomicBool::new(false);
        // The largest single-page part is the size budget, so every multi-page
        // range must be halved down to single pages.
        let singles = split_with_limits(pdf_fixture(4), &cancelled, 1, usize::MAX).unwrap();
        let budget = singles.iter().map(|part| part.bytes.len()).max().unwrap();
        let parts = split_with_limits(pdf_fixture(4), &cancelled, 200, budget).unwrap();
        assert_eq!(
            parts.iter().map(|p| p.page_count).collect::<Vec<_>>(),
            vec![Some(1); 4]
        );
        assert_eq!(page_numbers(&parts), vec![1, 2, 3, 4]);
    }

    #[test]
    fn a_single_page_over_the_size_limit_is_an_error() {
        let cancelled = AtomicBool::new(false);
        let error = split_with_limits(pdf_fixture(3), &cancelled, 200, 1)
            .err()
            .expect("single page cannot fit")
            .to_string();
        assert!(
            error.contains("page 1 exceeds the upload size limit"),
            "{error}"
        );
    }

    #[test]
    fn a_password_protected_pdf_over_the_limits_is_an_error() {
        use lopdf::{EncryptionState, EncryptionVersion, Permissions, StringFormat};

        let mut doc = Document::load_mem(&pdf_fixture(3)).unwrap();
        doc.trailer.set(
            "ID",
            vec![
                Object::String(b"agentero-split-id".to_vec(), StringFormat::Literal),
                Object::String(b"agentero-split-id".to_vec(), StringFormat::Literal),
            ],
        );
        let (owner_password, user_password) = ("owner", "secret");
        let state = EncryptionState::try_from(EncryptionVersion::V2 {
            document: &doc,
            owner_password,
            user_password,
            key_length: 128,
            permissions: Permissions::all(),
        })
        .unwrap();
        doc.encrypt(&state).unwrap();
        let mut encrypted = Vec::new();
        doc.save_to(&mut encrypted).unwrap();

        let cancelled = AtomicBool::new(false);
        // Within the limits the original bytes still go to MinerU untouched.
        let parts = split_with_limits(encrypted.clone(), &cancelled, 200, usize::MAX).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].bytes, encrypted);
        assert_eq!(parts[0].page_count, None);

        // Without the password lopdf sees no pages, so the page limit alone
        // cannot reject it: it is uploaded as before and MinerU decides.
        let parts = split_with_limits(encrypted.clone(), &cancelled, 1, usize::MAX).unwrap();
        assert_eq!(parts[0].bytes, encrypted);
        assert_eq!(parts[0].page_count, None);

        // Over the size limit it cannot be uploaded or split: a clear error.
        let error = split_with_limits(encrypted.clone(), &cancelled, 1, encrypted.len() - 1)
            .err()
            .expect("an encrypted PDF cannot be split")
            .to_string();
        assert!(error.contains("encrypted"), "{error}");
    }
}

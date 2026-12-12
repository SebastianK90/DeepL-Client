use anyhow::{Context, Result, ensure};
use pdfium_render::prelude::*;
use std::path::PathBuf;
mod layout;
pub fn library() -> Result<&'static Pdfium> {
    crate::embedded_pdfium::library()
}

fn font_path(family: &str, bold: bool, italic: bool) -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let root = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()))
        .join("Fonts");
    #[cfg(not(target_os = "windows"))]
    let root = {
        let bundled = std::env::current_exe().ok().and_then(|p| {
            p.parent()?
                .parent()
                .map(|dir| dir.join("share/fonts/truetype/dejavu"))
        });
        bundled
            .into_iter()
            .chain([
                PathBuf::from("/usr/share/fonts/truetype/dejavu"),
                PathBuf::from("/usr/share/fonts/TTF"),
            ])
            .find(|p| p.is_dir())
            .unwrap_or_else(|| PathBuf::from("/usr/share/fonts/truetype/dejavu"))
    };
    #[cfg(target_os = "windows")]
    let name = match (family.to_lowercase().as_str(), bold, italic) {
        (f, b, i) if f.contains("arial") || f.contains("helvetica") => match (b, i) {
            (true, true) => "arialbi.ttf",
            (true, false) => "arialbd.ttf",
            (false, true) => "ariali.ttf",
            _ => "arial.ttf",
        },
        (f, b, i) if f.contains("times") => match (b, i) {
            (true, true) => "timesbi.ttf",
            (true, false) => "timesbd.ttf",
            (false, true) => "timesi.ttf",
            _ => "times.ttf",
        },
        (f, b, i) if f.contains("calibri") => match (b, i) {
            (true, true) => "calibriz.ttf",
            (true, false) => "calibrib.ttf",
            (false, true) => "calibrii.ttf",
            _ => "calibri.ttf",
        },
        (_, true, true) => "segoeuiz.ttf",
        (_, true, false) => "segoeuib.ttf",
        (_, false, true) => "segoeuii.ttf",
        _ => "segoeui.ttf",
    };
    #[cfg(not(target_os = "windows"))]
    let _ = family;
    #[cfg(not(target_os = "windows"))]
    let name = match (bold, italic) {
        (true, true) => "DejaVuSans-BoldOblique.ttf",
        (true, false) => "DejaVuSans-Bold.ttf",
        (false, true) => "DejaVuSans-Oblique.ttf",
        _ => "DejaVuSans.ttf",
    };
    let path = root.join(name);
    ensure!(
        path.is_file(),
        "PDF replacement font missing: {}",
        path.display()
    );
    Ok(path)
}

#[cfg(test)]
pub fn translate(
    bytes: Vec<u8>,
    translator: impl FnMut(&str) -> Result<String>,
) -> Result<Vec<u8>> {
    translate_cancellable(bytes, translator, &mut || Ok(()))
}
pub fn translate_cancellable(
    bytes: Vec<u8>,
    mut translator: impl FnMut(&str) -> Result<String>,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<Vec<u8>> {
    check()?;
    ensure!(bytes.starts_with(b"%PDF-"), "Invalid PDF file.");
    let pdfium = library()?;
    let mut document = pdfium
        .load_pdf_from_byte_vec(bytes, None)
        .context("The PDF could not be opened (it may be encrypted).")?;
    ensure!(
        document.signatures().is_empty(),
        "Signed PDFs are not modified."
    );
    ensure!(document.pages().len() <= 500, "Maximal 500 PDF-Seiten.");
    // Embed full Unicode TrueType fonts rather than reuse an incomplete source subset.
    let mut paths = std::collections::HashSet::new();
    for page in document.pages().iter() {
        check()?;
        for object in page.objects().iter() {
            check()?;
            if let Some(text) = object.as_text_object() {
                let font = text.font();
                paths.insert(font_path(
                    &font.name(),
                    font.name().to_lowercase().contains("bold"),
                    font.is_italic(),
                )?);
            }
        }
    }
    let mut fonts = std::collections::HashMap::new();
    for path in paths {
        check()?;
        let data = std::fs::read(&path)?;
        let token = document.fonts_mut().load_true_type_from_file(&path, true)?;
        fonts.insert(path, (token, data));
    }
    let mut count = 0;
    let mut layout_work = 0usize;
    let mut layout_spans = 0usize;
    for mut page in document.pages().iter() {
        check()?;
        // Write the page content once, not after each of possibly thousands of object edits.
        page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
        // Do not silently return a partly translated page containing Form XObjects.
        ensure!(
            !page
                .objects()
                .iter()
                .any(|o| o.as_x_object_form_object().is_some()),
            "The PDF contains nested form objects; lossless editing is not supported yet."
        );
        let regions: Vec<_> = page
            .objects()
            .iter()
            .enumerate()
            .filter(|(_, object)| object.as_text_object().is_some())
            .map(|(index, object)| object.bounds().map(|bounds| (index, bounds.to_rect())))
            .collect::<std::result::Result<_, _>>()?;
        let content_right = regions
            .iter()
            .map(|(_, rect)| rect.right().value)
            .fold(0f32, f32::max);
        let units = layout::plan_page(&page, &mut layout_work, check)?;
        // A page without editable text (a picture, a scanned page, text kept only in
        // annotations) stays as it is. Only a document with no such text at all fails.
        if units.is_empty() {
            continue;
        }
        layout_spans += units.iter().map(|unit| unit.spans.len()).sum::<usize>();
        ensure!(layout_spans <= 100_000, "Document too large.");
        // Units are disjoint, ascending index ranges; work backwards so indices stay valid.
        for layout::Unit { members, mut spans } in units.into_iter().rev() {
            check()?;
            let index = members[0];
            // A merged run has no source font subset that covers new text; use the local font.
            let merged = members.len() > 1;
            let original = page.objects().get(index)?;
            let text = original.as_text_object().unwrap();
            ensure!(
                spans.iter().all(|span| span.text.chars().count() <= 5000),
                "A PDF text object exceeds 5,000 characters."
            );
            let matrix = text.matrix()?;
            let size = text.unscaled_font_size();
            if spans.len() > 1
                && matrix.b().abs() < 0.0001
                && matrix.c().abs() < 0.0001
                && matrix.a() > 0.
                && matrix.d() > 0.
            {
                let last = spans.last_mut().unwrap();
                let (left, baseline) =
                    matrix.apply_to_points(PdfPoints::new(last.x), PdfPoints::new(last.y));
                let tolerance = size.value * matrix.d() * 0.4;
                let right = regions
                    .iter()
                    .filter(|(other, rect)| {
                        !members.contains(other)
                            && rect.left().value > left.value + 0.1
                            && rect.bottom().value <= baseline.value + tolerance
                            && rect.top().value >= baseline.value - tolerance
                    })
                    .map(|(_, rect)| rect.left().value)
                    .fold(content_right, f32::min);
                let (right, _) = matrix
                    .invert()
                    .apply_to_points(PdfPoints::new(right), baseline);
                last.available = (right.value - last.x - size.value * 0.3).max(last.width);
            }
            let table_codes = spans.len() > 1
                && spans
                    .iter()
                    .any(|span| span.text.chars().any(|c| c.is_ascii_digit()));
            if !spans
                .iter()
                .any(|span| layout::translatable(&span.text, table_codes))
            {
                continue;
            }
            let font = text.font();
            let bold = font.name().to_lowercase().contains("bold");
            let (token, data) = &fonts[&font_path(&font.name(), bold, font.is_italic())?];
            let face = ttf_parser::Face::parse(data, 0)
                .map_err(|_| anyhow::anyhow!("Invalid PDF font."))?;
            // Translate the whole unit first: an unchanged unit (such as the collecting
            // pass) keeps its original objects and never needs the replacement font.
            let mut translations = Vec::with_capacity(spans.len());
            for span in &spans {
                check()?;
                let translate_span = layout::translatable(&span.text, table_codes);
                let translated = if translate_span {
                    count += 1;
                    translator(&span.text)?
                } else {
                    span.text.clone()
                };
                ensure!(!translated.trim().is_empty(), "Empty PDF translation.");
                ensure!(
                    translated.len() <= super::MAX_TRANSLATION_BYTES,
                    "Document too large."
                );
                translations.push(translated);
            }
            if spans
                .iter()
                .zip(&translations)
                .all(|(span, t)| *t == span.text)
            {
                continue;
            }
            let mut replacements = Vec::new();
            for (span, translated) in spans.into_iter().zip(translations) {
                let local = translated != span.text || merged;
                if local {
                    ensure!(
                        translated
                            .chars()
                            .all(|c| c.is_whitespace() || face.glyph_index(c).is_some()),
                        "The local PDF font does not contain all characters of the target language."
                    );
                }
                let selected_font = if local { *token } else { font.token() };
                let mut replacement =
                    PdfPageTextObject::new(&document, &translated, selected_font, size)?;
                replacement.set_fill_color(text.fill_color()?)?;
                replacement.set_render_mode(text.render_mode())?;
                replacement.set_stroke_color(text.stroke_color()?)?;
                replacement.set_stroke_width(text.stroke_width()?)?;
                let new_width = replacement.bounds()?.width().value.max(0.1);
                let fit = if local {
                    (span.available / new_width).min(1.0)
                } else {
                    1.
                };
                // Condense the text to 75 % at most, then make the font smaller. Below 35 %
                // the text may run past its field instead of failing the whole document.
                let condense = fit.max(0.75);
                let shrink = (fit / condense).max(0.35);
                let (x, y) = matrix.apply_to_points(PdfPoints::new(span.x), PdfPoints::new(span.y));
                replacement.reset_matrix(PdfMatrix::new(
                    matrix.a() * condense * shrink,
                    matrix.b() * condense * shrink,
                    matrix.c() * shrink,
                    matrix.d() * shrink,
                    x.value,
                    y.value,
                ))?;
                replacements.push(replacement);
            }
            drop(font);
            drop(original);
            for &member in members.iter().rev() {
                page.objects_mut().remove_object_at_index(member)?;
            }
            // Keep paint order: appending would move text above later graphics.
            for replacement in replacements.into_iter().rev() {
                page.objects_mut()
                    .insert_object_at_index(index, replacement.into())?;
            }
        }
        page.regenerate_content()?;
    }
    ensure!(
        count > 0,
        "The PDF contains no editable text. Scanned PDFs need layout OCR and are not supported yet."
    );
    Ok(document.save_to_bytes()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Requires embedded PDFium and replacement fonts"]
    fn subset_cid_fonts_keep_untranslated_numeric_rows_visible() -> Result<()> {
        let pdfium = library()?;
        let input = include_bytes!("../../tests/fixtures/pdf-positioned-cid-cells.pdf").to_vec();
        let output = translate(input.clone(), |source| {
            Ok(match source {
                "Green tea" => "Vihreä tee",
                "Product" => "Tuote",
                _ => source,
            }
            .to_owned())
        })?;
        fn ink(pdfium: &Pdfium, bytes: Vec<u8>) -> Result<usize> {
            let doc = pdfium.load_pdf_from_byte_vec(bytes, None)?;
            let page = doc.pages().get(0)?;
            let bitmap =
                page.render_with_config(&PdfRenderConfig::new().set_target_size(595, 842))?;
            let pixels = bitmap.as_raw_bytes();
            let mut count = 0;
            for y in 158..180 {
                for x in 295..490 {
                    let at = (y * bitmap.width() as usize + x) * 4;
                    if pixels[at..at + 3].iter().all(|v| *v < 180) {
                        count += 1;
                    }
                }
            }
            Ok(count)
        }
        let before = ink(pdfium, input)?;
        let after = ink(pdfium, output)?;
        assert!(before > 40);
        assert!(
            after * 10 >= before * 8,
            "unchanged numeric row disappeared: {before} → {after}"
        );
        Ok(())
    }
    #[test]
    #[ignore = "Requires embedded PDFium and replacement fonts"]
    fn positioned_table_cells_keep_columns_and_numeric_values() -> Result<()> {
        let pdfium = library()?;
        let input = include_bytes!("../../tests/fixtures/pdf-positioned-cells.pdf").to_vec();
        let mut calls = Vec::new();
        let output = translate(input, |source| {
            calls.push(source.to_string());
            ensure!(
                !source.contains("12.50"),
                "numeric cells must not be sent for translation"
            );
            Ok(match source {
                "Product" => "Tuote",
                "Quantity" => "Määrä",
                "VAT" => "ALV",
                "Unit price" => "Yksikköhinta",
                "Total" => "Yhteensä",
                "Green tea" => "Vihreä tee",
                _ => anyhow::bail!("Unexpected combined cell: {source}"),
            }
            .into())
        })?;
        assert_eq!(calls.len(), 6);
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let page = read.pages().get(0)?;
        let text = page.text()?;
        for (value, x, right) in [
            ("2", 300., 340.),
            ("B", 350., 400.),
            ("12.50 EUR", 420., 500.),
            ("25.00 EUR", 510., 580.),
        ] {
            let region = PdfRect::new(
                PdfPoints::new(690.),
                PdfPoints::new(x - 1.),
                PdfPoints::new(710.),
                PdfPoints::new(right),
            );
            assert_eq!(
                text.inside_rect(region).trim(),
                value,
                "cell {value} moved into another column"
            );
            assert!(
                text.chars()
                    .iter()
                    .any(|c| c.unicode_char() == value.chars().next()
                        && c.origin_x().is_ok_and(|v| (v.value - x).abs() < 0.1)
                        && c.origin_y().is_ok_and(|v| (v.value - 700.).abs() < 0.1)),
                "cell {value} origin moved"
            );
        }
        assert!(
            text.all()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains("Vihreä tee"),
            "Translated cell text: {:?}",
            text.all()
        );
        Ok(())
    }

    #[test]
    #[ignore = "Requires embedded PDFium and replacement fonts"]
    fn overlapping_objects_with_identical_matrices_keep_separate_text() -> Result<()> {
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let font = doc.fonts_mut().helvetica();
        {
            let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
            for value in ["Hello", "World"] {
                page.objects_mut().create_text_object(
                    PdfPoints::new(50.),
                    PdfPoints::new(700.),
                    value,
                    font,
                    PdfPoints::new(18.),
                )?;
            }
        }
        let mut calls = Vec::new();
        let output = translate(doc.save_to_bytes()?, |source| {
            calls.push(source.to_string());
            Ok(match source {
                "Hello" => "Hallo",
                "World" => "Welt",
                _ => anyhow::bail!("Objects merged"),
            }
            .into())
        })?;
        calls.sort();
        assert_eq!(calls, ["Hello", "World"]);
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let page = read.pages().get(0)?;
        // PDFium's page extractor may suppress overlapping output glyphs. Check
        // independent ownership before translation and separate objects afterward.
        assert_eq!(page.objects().len(), 2);
        for object in page.objects().iter() {
            let matrix = object.as_text_object().unwrap().matrix()?;
            assert!((matrix.e() - 50.).abs() < 0.1);
            assert!((matrix.f() - 700.).abs() < 0.1);
        }
        Ok(())
    }

    #[test]
    #[ignore = "Local private PDF inspection; requires DEEPL_PDF_INSPECT and DEEPL_PDF_JSON"]
    fn inspect_private_pdf_objects() -> Result<()> {
        let bytes = std::fs::read(std::env::var("DEEPL_PDF_INSPECT")?)?;
        let pdfium = library()?;
        let doc = pdfium.load_pdf_from_byte_vec(bytes, None)?;
        let mut pages = Vec::new();
        for page in doc.pages().iter() {
            let text_page = page.text()?;
            let mut objects = Vec::new();
            for (index, object) in page.objects().iter().enumerate() {
                if let Some(text) = object.as_text_object() {
                    let matrix = text.matrix()?;
                    let mut chars = Vec::new();
                    for c in text.chars(&text_page)?.iter() {
                        let (x, y) = matrix
                            .invert()
                            .apply_to_points(c.origin_x()?, c.origin_y()?);
                        let bounds = c.loose_bounds()?.transform(matrix.invert());
                        chars.push(serde_json::json!({"c":c.unicode_char(),"x":x.value,"y":y.value,"right":bounds.right().value,"generated":c.is_generated()?}));
                    }
                    let color = text.fill_color()?;
                    objects.push(serde_json::json!({"index":index,"text":text.text(),"matrix":[matrix.a(),matrix.b(),matrix.c(),matrix.d(),matrix.e(),matrix.f()],"font":text.font().name(),"size":text.unscaled_font_size().value,"mode":format!("{:?}",text.render_mode()),"color":[color.red(),color.green(),color.blue(),color.alpha()],"chars":chars}));
                }
            }
            pages.push(objects);
        }
        std::fs::write(
            std::env::var("DEEPL_PDF_JSON")?,
            serde_json::to_vec_pretty(&pages)?,
        )?;
        Ok(())
    }

    #[test]
    #[ignore = "Local PDF replay; requires explicit DEEPL_PDF_INPUT/OUTPUT/CALLS; never uses a network provider"]
    fn replay_private_pdf_with_local_translations() -> Result<()> {
        let bytes = std::fs::read(std::env::var("DEEPL_PDF_INPUT")?)?;
        let translations: Option<std::collections::HashMap<String, String>> =
            std::env::var("DEEPL_PDF_TRANSLATIONS")
                .ok()
                .map(|path| -> Result<_> { Ok(serde_json::from_slice(&std::fs::read(path)?)?) })
                .transpose()?;
        let mut calls = Vec::new();
        let result = translate(bytes, |source| {
            calls.push(source.to_owned());
            match &translations {
                Some(values) => values
                    .get(source)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("Missing local translation fixture")),
                None => Ok(source.to_owned()),
            }
        });
        std::fs::write(
            std::env::var("DEEPL_PDF_CALLS")?,
            serde_json::to_vec_pretty(&calls)?,
        )?;
        std::fs::write(std::env::var("DEEPL_PDF_OUTPUT")?, result?)?;
        Ok(())
    }

    #[test]
    #[ignore = "Requires embedded PDFium and replacement system fonts"]
    fn pdf_translation_preserves_text_and_graphics_paint_order() -> Result<()> {
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let font = doc.fonts_mut().helvetica();
        {
            let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
            page.objects_mut().create_text_object(
                PdfPoints::new(50.),
                PdfPoints::new(700.),
                "First",
                font,
                PdfPoints::new(18.),
            )?;
            page.objects_mut().create_path_object_rect(
                PdfRect::new(
                    PdfPoints::new(690.),
                    PdfPoints::new(40.),
                    PdfPoints::new(730.),
                    PdfPoints::new(140.),
                ),
                None,
                None,
                Some(PdfColor::WHITE),
            )?;
            page.objects_mut().create_text_object(
                PdfPoints::new(50.),
                PdfPoints::new(650.),
                "Second",
                font,
                PdfPoints::new(18.),
            )?;
        }
        let output = translate(doc.save_to_bytes()?, |text| Ok(format!("T{text}")))?;
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let page = read.pages().get(0)?;
        let objects: Vec<_> = page
            .objects()
            .iter()
            .map(|object| {
                object
                    .as_text_object()
                    .map(|text| text.text())
                    .unwrap_or_else(|| "[path]".into())
            })
            .collect();
        assert_eq!(objects, ["TFirst", "[path]", "TSecond"]);
        Ok(())
    }

    #[test]
    #[ignore = "Requires embedded PDFium and replacement system fonts"]
    fn pdf_translation_preserves_invisible_and_stroked_text() -> Result<()> {
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let font = doc.fonts_mut().helvetica();
        {
            let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
            for (y, mode) in [
                (700., PdfPageTextRenderMode::Invisible),
                (650., PdfPageTextRenderMode::StrokedUnfilled),
            ] {
                let mut text = page.objects_mut().create_text_object(
                    PdfPoints::new(50.),
                    PdfPoints::new(y),
                    "Hello",
                    font,
                    PdfPoints::new(18.),
                )?;
                text.as_text_object_mut().unwrap().set_render_mode(mode)?;
                text.set_stroke_color(PdfColor::RED)?;
                text.set_stroke_width(PdfPoints::new(2.))?;
            }
            page.regenerate_content()?;
        }
        let output = translate(doc.save_to_bytes()?, |_| Ok("Hallo".to_string()))?;
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let page = read.pages().get(0)?;
        let hidden = page.objects().get(0)?;
        assert_eq!(
            hidden.as_text_object().unwrap().render_mode(),
            PdfPageTextRenderMode::Invisible
        );
        let stroked = page.objects().get(1)?;
        assert_eq!(
            stroked.as_text_object().unwrap().render_mode(),
            PdfPageTextRenderMode::StrokedUnfilled
        );
        let color = stroked.stroke_color()?;
        assert_eq!((color.red(), color.green(), color.blue()), (255, 0, 0));
        assert!((stroked.stroke_width()?.value - 2.).abs() < 0.01);
        Ok(())
    }

    #[test]
    #[ignore = "Requires embedded PDFium and replacement system fonts"]
    fn picture_pages_stay_unchanged_while_text_pages_are_translated() -> Result<()> {
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let font = doc.fonts_mut().helvetica();
        let picture = PdfPageImageObject::new_from_jpeg_reader(
            &doc,
            std::io::Cursor::new(include_bytes!("../../tests/fixtures/pixel.jpg")),
        )?;
        let mut cover = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
        cover.objects_mut().add_image_object(picture)?;
        // A page number is text, but nothing to translate.
        cover.objects_mut().create_text_object(
            PdfPoints::new(290.),
            PdfPoints::new(30.),
            "1",
            font,
            PdfPoints::new(10.),
        )?;
        drop(cover);
        let mut body = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
        body.objects_mut().create_text_object(
            PdfPoints::new(50.),
            PdfPoints::new(700.),
            "Hallo Welt",
            font,
            PdfPoints::new(18.),
        )?;
        drop(body);
        let output = translate(doc.save_to_bytes()?, |text| {
            assert_eq!(text, "Hallo Welt");
            Ok("Hello world".into())
        })?;
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let cover = read.pages().get(0)?;
        assert!(
            cover
                .objects()
                .iter()
                .any(|o| o.as_image_object().is_some())
        );
        assert_eq!(cover.text()?.all().trim(), "1");
        // Windows fonts extract the space as a no-break space.
        let body = read.pages().get(1)?.text()?.all().replace('\u{a0}', " ");
        assert!(body.contains("Hello world"), "{body:?}");
        Ok(())
    }

    #[test]
    #[ignore = "Requires embedded PDFium and replacement system fonts"]
    fn unchanged_glyph_runs_never_need_the_replacement_font() -> Result<()> {
        // A Japanese browser PDF: the replacement fonts (DejaVu, Segoe UI) have no
        // Japanese glyphs, which must not matter while nothing is replaced.
        let Some(path) = [
            "/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf",
            "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf",
        ]
        .into_iter()
        .find(|p| std::path::Path::new(p).is_file()) else {
            eprintln!("skipped: no Japanese TrueType font installed");
            return Ok(());
        };
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let font = doc.fonts_mut().load_true_type_from_file(path, true)?;
        let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
        let mut x = 50.;
        for c in "日本語の文章です".chars() {
            let object = page.objects_mut().create_text_object(
                PdfPoints::new(x),
                PdfPoints::new(700.),
                c.to_string(),
                font,
                PdfPoints::new(18.),
            )?;
            x = object.bounds()?.right().value;
        }
        drop(page);
        let input = doc.save_to_bytes()?;
        let mut seen = Vec::new();
        let output = translate(input, |text| {
            seen.push(text.to_owned());
            Ok(text.to_owned())
        })?;
        assert_eq!(seen, ["日本語の文章です"]);
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        assert_eq!(read.pages().get(0)?.objects().len(), 8);
        Ok(())
    }

    #[test]
    #[ignore = "Requires embedded PDFium and replacement system fonts"]
    fn browser_pdfs_with_one_object_per_glyph_translate_whole_lines() -> Result<()> {
        // Firefox and Chrome print every glyph as its own text object.
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let font = doc.fonts_mut().helvetica();
        let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
        let mut x = 50.;
        for c in "Guten Tag 2026".chars() {
            if c != ' ' {
                let object = page.objects_mut().create_text_object(
                    PdfPoints::new(x),
                    PdfPoints::new(700.),
                    c.to_string(),
                    font,
                    PdfPoints::new(18.),
                )?;
                x = object.bounds()?.right().value;
            } else {
                x += 5.;
            }
        }
        // A separate column far to the right stays its own request.
        page.objects_mut().create_text_object(
            PdfPoints::new(400.),
            PdfPoints::new(700.),
            "Preis",
            font,
            PdfPoints::new(18.),
        )?;
        drop(page);
        let input = doc.save_to_bytes()?;
        // The collecting pass of document translation: unchanged lines keep their
        // original glyph objects and never touch the replacement font.
        let same = translate(input.clone(), |text| Ok(text.to_owned()))?;
        let objects = |bytes: Vec<u8>| -> Result<usize> {
            Ok(pdfium
                .load_pdf_from_byte_vec(bytes, None)?
                .pages()
                .get(0)?
                .objects()
                .len())
        };
        assert_eq!(objects(same)?, objects(input.clone())?);
        let mut calls = Vec::new();
        let output = translate(input, |text| {
            calls.push(text.to_owned());
            Ok(match text {
                "Guten Tag 2026" => "Dzień dobry 2026",
                "Preis" => "Cena",
                other => other,
            }
            .into())
        })?;
        assert_eq!(calls, ["Preis", "Guten Tag 2026"]);
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let text = read.pages().get(0)?.text()?.all();
        // Windows fonts extract other separators; compare letters and digits only.
        let plain: String = text.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        assert!(plain.contains("dobry2026"), "{text:?}");
        assert!(
            plain.contains("Cena") && !plain.contains("Guten"),
            "{text:?}"
        );
        Ok(())
    }

    #[test]
    #[ignore = "Requires embedded PDFium and replacement system fonts"]
    fn pdf_translation_keeps_numeric_pages_without_rejecting_the_document() -> Result<()> {
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let font = doc.fonts_mut().helvetica();
        for source in ["2026", "Hello"] {
            let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
            page.objects_mut().create_text_object(
                PdfPoints::new(50.),
                PdfPoints::new(700.),
                source,
                font,
                PdfPoints::new(18.),
            )?;
        }
        let output = translate(doc.save_to_bytes()?, |text| {
            assert_eq!(text, "Hello");
            Ok("Hallo".into())
        })?;
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        assert_eq!(read.pages().len(), 2);
        assert_eq!(read.pages().get(0)?.text()?.all().trim(), "2026");
        assert_eq!(read.pages().get(1)?.text()?.all().trim(), "Hallo");
        Ok(())
    }

    #[test]
    #[ignore = "Requires embedded PDFium and replacement system fonts"]
    fn rotated_pdf_text_shrinks_a_translation_that_exceeds_its_baseline() -> Result<()> {
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let font = doc.fonts_mut().helvetica();
        {
            let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
            let mut text = page.objects_mut().create_text_object(
                PdfPoints::ZERO,
                PdfPoints::ZERO,
                "Hello",
                font,
                PdfPoints::new(18.),
            )?;
            text.reset_matrix(PdfMatrix::new(0., 1., -1., 0., 100., 100.))?;
            page.regenerate_content()?;
        }
        let bytes = doc.save_to_bytes()?;
        let output = translate(bytes.clone(), |_| Ok("Hallo".to_string()))?;
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let page = read.pages().get(0)?;
        let object = page.objects().get(0)?;
        let matrix = object.matrix()?;
        assert_eq!(object.as_text_object().unwrap().text(), "Hallo");
        assert!(matrix.a().abs() < 0.001 && matrix.b() > 0.5);
        assert!((matrix.c() + 1.).abs() < 0.001 && matrix.d().abs() < 0.001);
        // A much longer translation is condensed and set smaller, never rejected.
        let output = translate(bytes, |_| Ok("Hello Hello Hello Hello Hello Hello".into()))?;
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let page = read.pages().get(0)?;
        let object = page.objects().get(0)?;
        let matrix = object.matrix()?;
        // Windows fonts extract the spaces as no-break spaces.
        assert_eq!(
            object
                .as_text_object()
                .unwrap()
                .text()
                .replace('\u{a0}', " "),
            "Hello Hello Hello Hello Hello Hello"
        );
        // Rotated by 90°: b scales along the baseline, c across it.
        assert!(matrix.b() < 0.75 && matrix.b() > 0.2, "{matrix:?}");
        assert!(-matrix.c() < 1. && -matrix.c() >= 0.35, "{matrix:?}");
        Ok(())
    }

    #[test]
    #[ignore = "Requires embedded PDFium and replacement system fonts"]
    fn pdf_roundtrip_preserves_page_and_graphics_and_translates_unicode() -> Result<()> {
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let font = doc.fonts_mut().helvetica();
        {
            let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
            page.objects_mut().create_text_object(
                PdfPoints::new(50.),
                PdfPoints::new(700.),
                "Hello world",
                font,
                PdfPoints::new(18.),
            )?;
            page.objects_mut().create_path_object_rect(
                PdfRect::new(
                    PdfPoints::new(100.),
                    PdfPoints::new(50.),
                    PdfPoints::new(150.),
                    PdfPoints::new(300.),
                ),
                Some(PdfColor::BLUE),
                Some(PdfPoints::new(1.)),
                Some(PdfColor::GREEN),
            )?;
        }
        let input = doc.save_to_bytes()?;
        let output = translate(input, |text| {
            assert_eq!(text, "Hello world");
            Ok("Grüße světe".into())
        })?;
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let page = read.pages().get(0)?;
        assert_eq!(page.width(), PdfPagePaperSize::a4().width());
        assert!(
            page.text()?.all().split_whitespace().collect::<Vec<_>>() == ["Grüße", "světe"],
            "Actual text: {:?}",
            page.text()?.all()
        );
        assert_eq!(
            page.objects()
                .iter()
                .filter(|o| o.as_path_object().is_some())
                .count(),
            1
        );
        let text = page
            .objects()
            .iter()
            .find(|o| o.as_text_object().is_some())
            .unwrap();
        let m = text.matrix()?;
        assert!((m.e() - 50.).abs() < 0.01);
        assert!((m.f() - 700.).abs() < 0.01);
        Ok(())
    }
}

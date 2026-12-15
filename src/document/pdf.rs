use anyhow::{Context, Result, ensure};
use pdfium_render::prelude::*;
use std::path::PathBuf;
mod layout;
mod paragraphs;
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
        // Facts about every unit, read before any object is removed.
        struct Style {
            index: usize,
            members: Vec<usize>,
            merged: bool,
            matrix: PdfMatrix,
            size: PdfPoints,
            original_font: PdfFontToken,
            local_font: PathBuf,
            fill: PdfColor,
            stroke: PdfColor,
            stroke_width: PdfPoints,
            render: PdfPageTextRenderMode,
        }
        // One span of one unit, with its place on the page.
        struct Place {
            unit: usize,
            span: layout::Span,
            translatable: bool,
            horizontal: bool,
            piece: paragraphs::Piece,
        }
        let mut styles = Vec::with_capacity(units.len());
        let mut places = Vec::new();
        for (unit, layout::Unit { members, mut spans }) in units.into_iter().enumerate() {
            check()?;
            let index = members[0];
            let original = page.objects().get(index)?;
            let text = original.as_text_object().unwrap();
            ensure!(
                spans.iter().all(|span| span.text.chars().count() <= 5000),
                "A PDF text object exceeds 5,000 characters."
            );
            let matrix = text.matrix()?;
            let size = text.unscaled_font_size();
            let horizontal = matrix.b().abs() < 0.0001
                && matrix.c().abs() < 0.0001
                && matrix.a() > 0.
                && matrix.d() > 0.;
            if spans.len() > 1 && horizontal {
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
            let font = text.font();
            let bold = font.name().to_lowercase().contains("bold");
            let local_font = font_path(&font.name(), bold, font.is_italic())?;
            for span in spans {
                let (x, y) = matrix.apply_to_points(PdfPoints::new(span.x), PdfPoints::new(span.y));
                let (right, _) = matrix
                    .apply_to_points(PdfPoints::new(span.x + span.width), PdfPoints::new(span.y));
                places.push(Place {
                    unit,
                    translatable: layout::translatable(&span.text, table_codes),
                    horizontal,
                    piece: paragraphs::Piece {
                        text: span.text.clone(),
                        x: x.value,
                        y: y.value,
                        right: right.value,
                        size: size.value * matrix.d().abs(),
                    },
                    span,
                });
            }
            styles.push(Style {
                index,
                merged: members.len() > 1,
                members,
                matrix,
                size,
                original_font: font.token(),
                local_font,
                fill: text.fill_color()?,
                stroke: text.stroke_color()?,
                stroke_width: text.stroke_width()?,
                render: text.render_mode(),
            });
        }
        // Horizontal text is translated paragraph by paragraph: a sentence split by
        // links, bold words or font fallbacks is one text for the translator.
        let horizontal: Vec<usize> = (0..places.len())
            .filter(|&i| places[i].horizontal)
            .collect();
        let pieces: Vec<_> = horizontal
            .iter()
            .map(|&i| places[i].piece.clone())
            .collect();
        // Thin vertical lines are table cell borders: text does not join across them.
        let walls: Vec<(f32, f32, f32)> = page
            .objects()
            .iter()
            .filter(|object| object.as_path_object().is_some())
            .filter_map(|object| object.bounds().ok())
            .map(|b| b.to_rect())
            .filter(|r| r.width().value <= 2. && r.height().value >= 4.)
            .map(|r| {
                (
                    (r.left().value + r.right().value) / 2.,
                    r.bottom().value,
                    r.top().value,
                )
            })
            .collect();
        let mut groups: Vec<Vec<Vec<usize>>> = paragraphs::paragraphs(&pieces, &walls)
            .into_iter()
            .map(|p| {
                p.into_iter()
                    .map(|line| line.into_iter().map(|i| horizontal[i]).collect())
                    .collect()
            })
            .collect();
        groups.extend(
            (0..places.len())
                .filter(|&i| !places[i].horizontal)
                .map(|i| vec![vec![i]]),
        );
        let all: Vec<_> = places.iter().map(|p| p.piece.clone()).collect();
        // The unit holding most of a group's characters gives the paragraph its style.
        let main_unit = |group: &[Vec<usize>]| {
            let mut weight = std::collections::HashMap::new();
            for &i in group.iter().flatten() {
                *weight.entry(places[i].unit).or_insert(0) += places[i].span.text.len();
            }
            weight
                .into_iter()
                .max_by_key(|&(unit, w)| (w, std::cmp::Reverse(unit)))
                .unwrap()
                .0
        };
        let look = |u: usize| {
            let f = styles[u].fill;
            (
                &styles[u].local_font,
                [f.red(), f.green(), f.blue(), f.alpha()],
                // Smaller parts (a rank "(3.)", a footnote mark) keep their size.
                (styles[u].size.value * styles[u].matrix.d().abs() * 10.).round() as i32,
            )
        };
        // Clickable link areas and the thin underline paths below them, read before
        // anything moves. A link that wraps over two lines has one area per line.
        struct Link {
            annotations: Vec<usize>,
            uri: Option<String>,
            text: String,
            group: usize,
            line: usize,
            x: f32,
            // Which occurrence of its text in the paragraph it is.
            nth: usize,
            // Bottom and top of the area, relative to the baseline of its text.
            drop: (f32, f32),
            // Bottom (relative to the baseline), height and color of the underline.
            underline: Option<(f32, f32, PdfColor)>,
            candidates: Vec<String>,
        }
        let mut links: Vec<Link> = Vec::new();
        {
            let thin: Vec<(PdfRect, PdfColor)> = page
                .objects()
                .iter()
                .filter_map(|object| {
                    let path = object.as_path_object()?;
                    let rect = object.bounds().ok()?.to_rect();
                    let filled = path.fill_mode().ok()? != PdfPathFillMode::None;
                    let color = if filled {
                        object.fill_color()
                    } else {
                        object.stroke_color()
                    };
                    (rect.height().value <= 2.).then_some((rect, color.ok()?))
                })
                .collect();
            let page_text = page.text()?;
            for (index, annotation) in page.annotations().iter().enumerate() {
                check()?;
                let Some(link) = annotation.as_link_annotation() else {
                    continue;
                };
                let Ok(rect) = annotation.bounds() else {
                    continue;
                };
                let (left, right) = (rect.left().value, rect.right().value);
                let (bottom, top) = (rect.bottom().value, rect.top().value);
                let found = groups.iter().enumerate().find_map(|(g, group)| {
                    group.iter().enumerate().find_map(|(l, line)| {
                        line.iter()
                            .find(|&&i| {
                                let p = &all[i];
                                p.x < right - 0.5
                                    && p.right > left + 0.5
                                    && (bottom - 1. ..=top).contains(&p.y)
                                    && top - bottom <= 2.5 * p.size
                            })
                            .map(|&i| (g, l, all[i].y))
                    })
                });
                let Some((group, line, baseline)) = found else {
                    continue;
                };
                // The middle of the area: neighbors above, below and beside stay out.
                let inset = (top - bottom) / 4.;
                let text = page_text
                    .inside_rect(PdfRect::new(
                        PdfPoints::new(bottom + inset),
                        PdfPoints::new(left + 0.5),
                        PdfPoints::new(top - inset),
                        PdfPoints::new(right - 0.5),
                    ))
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if !text.chars().any(char::is_alphanumeric) {
                    continue;
                }
                // Which occurrence of its words the link is: count them in the lines
                // above and in the same line left of it.
                let lines = &groups[group];
                let mut before: Vec<String> = lines[..line]
                    .iter()
                    .flatten()
                    .map(|&i| all[i].text.clone())
                    .collect();
                before.push(page_text.inside_rect(PdfRect::new(
                    PdfPoints::new(bottom + inset),
                    PdfPoints::new(all[lines[line][0]].x - 1.),
                    PdfPoints::new(top - inset),
                    PdfPoints::new(left - 0.5),
                )));
                let nth = paragraphs::count(&before.join(" "), &text);
                let underline = thin.iter().find_map(|(u, color)| {
                    let middle = (u.left().value + u.right().value) / 2.;
                    ((left..=right).contains(&middle)
                        && u.bottom().value >= bottom - 1.
                        && u.top().value <= top)
                        .then_some((u.bottom().value - baseline, u.height().value, *color))
                });
                let uri = link
                    .link()
                    .ok()
                    .and_then(|l| l.action()?.as_uri_action()?.uri().ok());
                links.push(Link {
                    annotations: vec![index],
                    uri,
                    text,
                    group,
                    line,
                    x: left,
                    nth,
                    drop: (bottom - baseline, top - baseline),
                    underline,
                    candidates: Vec::new(),
                });
            }
            links.sort_by(|a, b| {
                (a.group, a.line)
                    .cmp(&(b.group, b.line))
                    .then(a.x.total_cmp(&b.x))
            });
            // The two halves of a wrapped link become one link again.
            let mut merged: Vec<Link> = Vec::new();
            for link in links {
                match merged.last_mut() {
                    Some(last)
                        if last.uri.is_some()
                            && last.uri == link.uri
                            && last.group == link.group
                            && last.line + 1 == link.line =>
                    {
                        last.annotations.extend(link.annotations);
                        match last.text.strip_suffix('-') {
                            Some(start) => last.text = format!("{start}{}", link.text),
                            None => last.text = format!("{} {}", last.text, link.text),
                        }
                        last.line = link.line;
                    }
                    _ => merged.push(link),
                }
            }
            links = merged;
        }
        // Where each found link is after translation: (left, right, baseline) per line.
        type Areas = Vec<(f32, f32, f32)>;
        let mut moves: Vec<(usize, Areas)> = Vec::new();
        // Per group: the translation, or None when nothing changes.
        let mut replaced: Vec<Option<String>> = Vec::with_capacity(groups.len());
        // Per group: parts in another font or color (bold, italic, links), each with its
        // unit and the texts to look for in the translation.
        let mut styled: Vec<Vec<(usize, Vec<String>)>> = Vec::with_capacity(groups.len());
        for (g, group) in groups.iter().enumerate() {
            check()?;
            let source = paragraphs::text(&all, group);
            let single = group.len() == 1 && group[0].len() == 1;
            let translatable = if single {
                places[group[0][0]].translatable
            } else {
                layout::translatable(&source, false)
            };
            styled.push(Vec::new());
            if !translatable {
                replaced.push(None);
                continue;
            }
            count += 1;
            let translated = translator(&source)?;
            ensure!(!translated.trim().is_empty(), "Empty PDF translation.");
            ensure!(
                translated.len() <= super::MAX_TRANSLATION_BYTES,
                "Document too large."
            );
            // Styled parts are collected before the unchanged check: the collecting pass
            // returns every text unchanged and must still see them to batch them.
            if !single {
                let main = look(main_unit(group));
                // Runs of consecutive pieces sharing one look other than the paragraph's.
                let mut runs: Vec<(usize, String, usize)> = Vec::new();
                let mut previous: Option<usize> = None;
                for line in group {
                    for &i in line {
                        let unit = places[i].unit;
                        let continues = previous.is_some_and(|p| {
                            look(places[p].unit) == look(unit)
                                && runs.last().is_some_and(|r| r.2 == p)
                        });
                        if look(unit) != main {
                            if continues {
                                let run = runs.last_mut().unwrap();
                                let p = &all[run.2];
                                if all[i].y != p.y || all[i].x - p.right > 0.18 * all[i].size {
                                    run.1.push(' ');
                                }
                                run.1.push_str(&all[i].text);
                                run.2 = i;
                            } else {
                                runs.push((unit, all[i].text.clone(), i));
                            }
                        }
                        previous = Some(i);
                    }
                }
                for (unit, text, _) in runs {
                    let text = text.trim().to_owned();
                    if text.is_empty() || text == source {
                        continue;
                    }
                    let mut candidates = Vec::new();
                    // A symbol or number (a colored arrow) stays as it is.
                    if text.chars().any(char::is_alphabetic) && layout::translatable(&text, false) {
                        let own = translator(&text)?;
                        check()?;
                        if !own.trim().is_empty() && own.len() <= super::MAX_TRANSLATION_BYTES {
                            candidates.push(own);
                        }
                    }
                    // Names often stay as they are.
                    candidates.push(text);
                    styled.last_mut().unwrap().push((unit, candidates));
                }
            }
            // Link texts are translated too, to find them again in the translation.
            for link in links.iter_mut().filter(|l| l.group == g) {
                if link.text == source.trim() {
                    link.candidates.push(translated.clone());
                } else if layout::translatable(&link.text, false) {
                    let own = translator(&link.text)?;
                    check()?;
                    if !own.trim().is_empty() && own.len() <= super::MAX_TRANSLATION_BYTES {
                        link.candidates.push(own);
                    }
                }
                link.candidates.push(link.text.clone());
            }
            if translated == source {
                replaced.push(None);
                continue;
            }
            replaced.push(Some(translated));
        }
        // Units with changed text are rebuilt; each changed group is written once, at the
        // first of its units, in the style of the unit holding most of its text.
        let mut owner = vec![None; places.len()];
        for (g, group) in groups.iter().enumerate() {
            for &i in group.iter().flatten() {
                owner[i] = Some(g);
            }
        }
        let mut anchored: Vec<Vec<usize>> = vec![Vec::new(); styles.len()];
        let mut changed_units = vec![false; styles.len()];
        for (g, group) in groups.iter().enumerate() {
            if replaced[g].is_none() {
                continue;
            }
            let units: Vec<usize> = group.iter().flatten().map(|&i| places[i].unit).collect();
            for &u in &units {
                changed_units[u] = true;
            }
            anchored[*units.iter().min_by_key(|&&u| styles[u].index).unwrap()].push(g);
        }
        #[allow(clippy::too_many_arguments)]
        fn make<'a>(
            document: &PdfDocument<'a>,
            fonts: &std::collections::HashMap<PathBuf, (PdfFontToken, Vec<u8>)>,
            style: &Style,
            text: &str,
            local: bool,
            origin: (f32, f32),
            room: f32,
            scale: Option<f32>,
        ) -> Result<PdfPageTextObject<'a>> {
            let (token, data) = &fonts[&style.local_font];
            if local {
                let face = ttf_parser::Face::parse(data, 0)
                    .map_err(|_| anyhow::anyhow!("Invalid PDF font."))?;
                ensure!(
                    text.chars()
                        .all(|c| c.is_whitespace() || face.glyph_index(c).is_some()),
                    "The local PDF font does not contain all characters of the target language."
                );
            }
            let font = if local { *token } else { style.original_font };
            let mut object = PdfPageTextObject::new(document, text, font, style.size)?;
            object.set_fill_color(style.fill)?;
            object.set_render_mode(style.render)?;
            object.set_stroke_color(style.stroke)?;
            object.set_stroke_width(style.stroke_width)?;
            let width = object.bounds()?.width().value.max(0.1);
            let fit = match scale {
                Some(scale) => scale,
                None if local => (room / width).min(1.0),
                None => 1.,
            };
            // Condense the text to 75 % at most, then make the font smaller. Below 35 %
            // the text may run past its field instead of failing the whole document.
            let condense = fit.max(0.75);
            let shrink = (fit / condense).max(0.35);
            let m = style.matrix;
            object.reset_matrix(PdfMatrix::new(
                m.a() * condense * shrink,
                m.b() * condense * shrink,
                m.c() * shrink,
                m.d() * shrink,
                origin.0,
                origin.1,
            ))?;
            Ok(object)
        }
        // Units are disjoint, ascending index ranges; work backwards so indices stay valid.
        for u in (0..styles.len()).rev() {
            check()?;
            if !changed_units[u] {
                continue;
            }
            let style = &styles[u];
            let mut objects = Vec::new();
            // Text of this unit outside changed groups is set again as it was.
            for (i, place) in places.iter().enumerate().filter(|(_, p)| p.unit == u) {
                if owner[i].is_some_and(|g| replaced[g].is_some()) {
                    continue;
                }
                objects.push(make(
                    &document,
                    &fonts,
                    style,
                    &place.span.text,
                    style.merged,
                    (place.piece.x, place.piece.y),
                    place.span.available,
                    None,
                )?);
            }
            for &g in &anchored[u] {
                let group = &groups[g];
                let main = &styles[main_unit(group)];
                let translated = replaced[g].as_deref().unwrap();
                // The styled parts found in the translation, in a font that has their glyphs.
                let mut faces = std::collections::HashMap::new();
                for path in std::iter::once(&main.local_font)
                    .chain(styled[g].iter().map(|(u, _)| &styles[*u].local_font))
                {
                    if !faces.contains_key(path) {
                        let face = ttf_parser::Face::parse(&fonts[path].1, 0)
                            .map_err(|_| anyhow::anyhow!("Invalid PDF font."))?;
                        faces.insert(path.clone(), face);
                    }
                }
                let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
                let mut range_units = Vec::new();
                for (unit, candidates) in &styled[g] {
                    let face = &faces[&styles[*unit].local_font];
                    // A symbol or number is only safe to style when it occurs once.
                    let certain = candidates
                        .iter()
                        .any(|c| c.chars().any(char::is_alphabetic))
                        || paragraphs::count(translated, &candidates[0]) == 1;
                    if certain
                        && let Some(range) = paragraphs::find(translated, candidates, &ranges, 0)
                        && translated[range.clone()]
                            .chars()
                            .all(|c| c.is_whitespace() || face.glyph_index(c).is_some())
                    {
                        ranges.push(range);
                        range_units.push(*unit);
                    }
                }
                let style_of = |token: &paragraphs::Token| {
                    token.style.map_or(main, |s| &styles[range_units[s]])
                };
                // Set the paragraph like a text editor: measured words, lines filled left
                // to right, one scale for all lines so they look alike.
                let measure = |style: &Style, text: &str| -> f32 {
                    let face = &faces[&style.local_font];
                    let em = style.size.value * style.matrix.a() / f32::from(face.units_per_em());
                    text.chars()
                        .filter_map(|c| face.glyph_index(c))
                        .filter_map(|glyph| face.glyph_hor_advance(glyph))
                        .map(|advance| f32::from(advance) * em)
                        .sum()
                };
                // A link is the same occurrence of its words as in the original: the same
                // word may occur elsewhere in the paragraph without being a link.
                let mut found: Vec<(usize, std::ops::Range<usize>)> = Vec::new();
                let mut taken = Vec::new();
                for (n, link) in links.iter().enumerate().filter(|(_, l)| l.group == g) {
                    if let Some(range) =
                        paragraphs::find(translated, &link.candidates, &taken, link.nth)
                    {
                        taken.push(range.clone());
                        found.push((n, range));
                    }
                }
                if group.len() == 1 && group[0].len() == 1 {
                    let first = &places[group[0][0]];
                    let object = make(
                        &document,
                        &fonts,
                        main,
                        translated,
                        true,
                        (first.piece.x, first.piece.y),
                        first.span.available,
                        None,
                    )?;
                    // One text object: a link lies at its share of the object's width.
                    let bounds = object.bounds()?;
                    let unit = bounds.width().value / measure(main, translated).max(0.1);
                    for (n, range) in found {
                        let to = |end: usize| {
                            bounds.left().value + measure(main, &translated[..end]) * unit
                        };
                        moves.push((n, vec![(to(range.start), to(range.end), first.piece.y)]));
                    }
                    objects.push(object);
                    continue;
                }
                let tokens = paragraphs::tokens(translated, &ranges);
                let width: Vec<f32> = tokens
                    .iter()
                    .map(|t| measure(style_of(t), &translated[t.start..t.end]))
                    .collect();
                let space: Vec<f32> = tokens.iter().map(|t| measure(style_of(t), " ")).collect();
                let rooms = paragraphs::rooms(&all, group);
                // 26 % is the smallest size the single-line rule reaches (75 % x 35 %).
                let (lines, scale) = paragraphs::fill(&tokens, &width, &space, &rooms, 0.26);
                // Where each token starts, and the baseline of its line.
                let mut at = vec![(0f32, 0f32); tokens.len()];
                for (line, range) in group.iter().zip(lines) {
                    let first = &places[line[0]];
                    let mut x = first.piece.x;
                    // Consecutive tokens of one style form one text object.
                    let mut segment: Option<(usize, f32, String)> = None;
                    for i in range {
                        let token = &tokens[i];
                        let gap = if token.spaced && segment.is_some() {
                            space[i]
                        } else {
                            0.
                        };
                        let key = token.style.map_or(usize::MAX, |s| range_units[s]);
                        match &mut segment {
                            Some((k, _, text)) if *k == key => {
                                if gap > 0. {
                                    text.push(' ');
                                }
                            }
                            _ => {
                                if let Some((k, start, text)) = segment.take() {
                                    let style = if k == usize::MAX { main } else { &styles[k] };
                                    objects.push(make(
                                        &document,
                                        &fonts,
                                        style,
                                        &text,
                                        true,
                                        (start, first.piece.y),
                                        0.,
                                        Some(scale),
                                    )?);
                                }
                                segment = Some((key, x + gap * scale, String::new()));
                            }
                        }
                        segment
                            .as_mut()
                            .unwrap()
                            .2
                            .push_str(&translated[token.start..token.end]);
                        at[i] = (x + gap * scale, first.piece.y);
                        x += (gap + width[i]) * scale;
                    }
                    if let Some((k, start, text)) = segment {
                        let style = if k == usize::MAX { main } else { &styles[k] };
                        objects.push(make(
                            &document,
                            &fonts,
                            style,
                            &text,
                            true,
                            (start, first.piece.y),
                            0.,
                            Some(scale),
                        )?);
                    }
                }
                for (n, range) in found {
                    let mut areas: Vec<(f32, f32, f32)> = Vec::new();
                    for (i, token) in tokens.iter().enumerate() {
                        if token.start >= range.end || range.start >= token.end {
                            continue;
                        }
                        let part = |to: usize| {
                            measure(style_of(token), &translated[token.start..to]) * scale
                        };
                        let left = at[i].0 + part(range.start.max(token.start));
                        let right = at[i].0 + part(range.end.min(token.end));
                        match areas.last_mut() {
                            Some(area) if area.2 == at[i].1 => area.1 = right,
                            _ => areas.push((left, right, at[i].1)),
                        }
                    }
                    if !areas.is_empty() {
                        moves.push((n, areas));
                    }
                }
            }
            for &member in style.members.iter().rev() {
                page.objects_mut().remove_object_at_index(member)?;
            }
            // Keep paint order: appending would move text above later graphics.
            for object in objects.into_iter().rev() {
                page.objects_mut()
                    .insert_object_at_index(style.index, object.into())?;
            }
        }
        // Link underlines (also under raised footnote marks) are separate thin paths. Under
        // text that was set anew they would mark the wrong words, so those within changed
        // lines are removed. Wider rules (such as under headings) stay.
        let changed_lines: Vec<(f32, f32, f32, f32)> = groups
            .iter()
            .zip(&replaced)
            .filter(|(_, lines)| lines.is_some())
            .flat_map(|(group, _)| group.iter())
            .map(|line| {
                let right = line.iter().map(|&i| all[i].right).fold(f32::MIN, f32::max);
                let size = line.iter().map(|&i| all[i].size).fold(0., f32::max);
                (all[line[0]].x, right, all[line[0]].y, size)
            })
            .collect();
        let underlines: Vec<usize> = page
            .objects()
            .iter()
            .enumerate()
            .filter(|(_, object)| object.as_path_object().is_some())
            .filter_map(|(index, object)| Some((index, object.bounds().ok()?.to_rect())))
            .filter(|(_, rect)| {
                let (left, right) = (rect.left().value, rect.right().value);
                let (bottom, top) = (rect.bottom().value, rect.top().value);
                changed_lines.iter().any(|&(x, end, y, size)| {
                    top - bottom <= 0.15 * size + 0.5
                        && left >= x - 1.
                        && right <= end + 1.
                        && bottom >= y - 0.4 * size
                        && top <= y + 0.5 * size
                })
            })
            .map(|(index, _)| index)
            .collect();
        for index in underlines.into_iter().rev() {
            page.objects_mut().remove_object_at_index(index)?;
        }
        // Found links get their underline and their clickable area at the new place.
        for (n, mut areas) in moves {
            let link = &links[n];
            if let Some((offset, height, color)) = link.underline {
                for &(left, right, y) in &areas {
                    page.objects_mut().create_path_object_rect(
                        PdfRect::new(
                            PdfPoints::new(y + offset),
                            PdfPoints::new(left),
                            PdfPoints::new(y + offset + height),
                            PdfPoints::new(right),
                        ),
                        None,
                        None,
                        Some(color),
                    )?;
                }
            }
            // shortcut: no new link areas are created (PDFium gives them a visible border),
            // so a link that now wraps over more lines than before is clickable on its
            // widest parts only; create areas once the border can be set to none.
            areas.sort_by(|a, b| (b.1 - b.0).total_cmp(&(a.1 - a.0)));
            for (k, &index) in link.annotations.iter().enumerate() {
                // A link that needs fewer lines than before keeps its spare areas empty.
                let (left, right, y) = match areas.get(k) {
                    Some(&area) => area,
                    None => (areas[0].0, areas[0].0, areas[0].2),
                };
                page.annotations().get(index)?.set_bounds(PdfRect::new(
                    PdfPoints::new(y + link.drop.0),
                    PdfPoints::new(left),
                    PdfPoints::new(y + link.drop.1),
                    PdfPoints::new(right),
                ))?;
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
        assert_eq!(calls, ["Guten Tag 2026", "Preis"]);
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
    fn bold_words_keep_their_font_in_translated_paragraphs() -> Result<()> {
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let regular = doc.fonts_mut().helvetica();
        let bold = doc.fonts_mut().helvetica_bold();
        let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
        let mut x = 50.;
        for (text, font) in [
            ("Die", regular),
            ("Volksfront", bold),
            ("ist eine Partei", regular),
        ] {
            let object = page.objects_mut().create_text_object(
                PdfPoints::new(x),
                PdfPoints::new(700.),
                text,
                font,
                PdfPoints::new(12.),
            )?;
            x = object.bounds()?.right().value + 3.;
        }
        drop(page);
        let input = doc.save_to_bytes()?;
        // The collecting pass sees the bold part too, so it is batched with the rest.
        let mut seen = Vec::new();
        translate(input.clone(), |text| {
            seen.push(text.to_owned());
            Ok(text.to_owned())
        })?;
        assert_eq!(seen, ["Die Volksfront ist eine Partei", "Volksfront"]);
        let output = translate(input, |text| Ok(text.to_uppercase()))?;
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let page = read.pages().get(0)?;
        let mut styled = Vec::new();
        for object in page.objects().iter() {
            if let Some(text) = object.as_text_object() {
                let name = text.font().name().to_lowercase();
                styled.push((
                    text.text().trim().replace('\u{a0}', " "),
                    name.contains("bold"),
                ));
            }
        }
        assert!(styled.contains(&("VOLKSFRONT".into(), true)), "{styled:?}");
        assert!(
            styled.iter().any(|(t, b)| t.starts_with("DIE") && !b),
            "{styled:?}"
        );
        Ok(())
    }

    #[test]
    #[ignore = "Requires embedded PDFium and replacement system fonts"]
    fn links_and_their_underlines_follow_the_translated_words() -> Result<()> {
        let pdfium = library()?;
        let mut doc = pdfium.create_new_pdf()?;
        let font = doc.fonts_mut().helvetica();
        let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
        let (mut x, mut link) = (50., (0., 0.));
        for text in ["Die Stadt Berlin und", "Berlin", "sind bekannt"] {
            let object = page.objects_mut().create_text_object(
                PdfPoints::new(x),
                PdfPoints::new(700.),
                text,
                font,
                PdfPoints::new(12.),
            )?;
            let right = object.bounds()?.right().value;
            if text == "Berlin" {
                link = (x, right);
            }
            // Wide enough to read as a space with any font metrics.
            x = right + 5.;
        }
        let area = |bottom: f32, top: f32| {
            PdfRect::new(
                PdfPoints::new(bottom),
                PdfPoints::new(link.0),
                PdfPoints::new(top),
                PdfPoints::new(link.1),
            )
        };
        page.objects_mut().create_path_object_rect(
            area(697., 697.75),
            None,
            None,
            Some(PdfColor::new(170, 170, 170, 255)),
        )?;
        page.annotations_mut()
            .create_link_annotation("https://example.org/berlin")?
            .set_bounds(area(697., 712.))?;
        drop(page);
        // The text in front of the link changes, so the link moves; the second "Berlin"
        // is the link, not the first.
        let output = translate(doc.save_to_bytes()?, |text| {
            Ok(match text {
                "Berlin" => "Berlin".into(),
                other => other.replace("Die Stadt", "Das schöne große Dorf"),
            })
        })?;
        let read = pdfium.load_pdf_from_byte_vec(output, None)?;
        let page = read.pages().get(0)?;
        let bounds = page.annotations().get(0)?.bounds()?;
        // Everything before the link, including the first "Berlin", is left of it.
        let before = page.text()?.inside_rect(PdfRect::new(
            bounds.bottom(),
            PdfPoints::new(0.),
            bounds.top(),
            bounds.left(),
        ));
        assert!(
            before.contains("Berlin") && before.contains("und"),
            "{before:?} {bounds:?}"
        );
        let inside = page.text()?.inside_rect(PdfRect::new(
            bounds.bottom() + PdfPoints::new(4.),
            bounds.left() + PdfPoints::new(0.5),
            bounds.top() - PdfPoints::new(4.),
            bounds.right() - PdfPoints::new(0.5),
        ));
        assert_eq!(inside.trim(), "Berlin");
        let underlines: Vec<_> = page
            .objects()
            .iter()
            .filter(|o| o.as_path_object().is_some())
            .map(|o| o.bounds().map(|b| b.to_rect()))
            .collect::<std::result::Result<_, _>>()?;
        assert_eq!(underlines.len(), 1);
        assert!(
            (underlines[0].left().value - bounds.left().value).abs() < 0.5
                && (underlines[0].right().value - bounds.right().value).abs() < 0.5,
            "{underlines:?} {bounds:?}"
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

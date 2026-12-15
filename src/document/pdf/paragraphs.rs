//! Rebuilds paragraphs from positioned text pieces, so a sentence split by links,
//! bold words or font fallbacks is translated as one text, then sets the
//! translation over the original lines at one size, like a text editor.
//! Page coordinates, y grows upwards.

#[derive(Clone, Debug)]
pub(super) struct Piece {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub right: f32,
    pub size: f32,
}

/// Lines top to bottom, each with its pieces in reading order (indices into the input).
pub(super) type Paragraph = Vec<Vec<usize>>;

fn similar(a: f32, b: f32) -> bool {
    a <= b * 1.25 && b <= a * 1.25
}

/// Exactly the same size and baseline, as the stretched words of justified text have.
fn exact_line(a: &Piece, b: &Piece) -> bool {
    let big = a.size.max(b.size);
    (a.size - b.size).abs() <= 0.05 * big && (a.y - b.y).abs() <= 0.2 * big
}

/// Same baseline and size, or a smaller raised or lowered mark such as a footnote "[1]".
fn same_line(a: &Piece, b: &Piece) -> bool {
    let big = a.size.max(b.size);
    let dy = (a.y - b.y).abs();
    (similar(a.size, b.size) && dy <= 0.4 * big)
        || (a.size.min(b.size) >= 0.5 * big && dy <= 0.6 * big)
}

/// Appends each item, left to right, to the closest open group it continues.
fn chain<'a, T>(
    mut items: Vec<T>,
    first: impl Fn(&T) -> &'a Piece,
    last: impl Fn(&T) -> &'a Piece,
    same: impl Fn(&Piece, &Piece) -> bool,
    fits: impl Fn(&Piece, &Piece, f32) -> bool,
) -> Vec<Vec<T>> {
    items.sort_by(|a, b| first(a).x.total_cmp(&first(b).x));
    let mut groups: Vec<Vec<T>> = Vec::new();
    for item in items {
        let p = first(&item);
        let best = groups
            .iter()
            .enumerate()
            .filter(|(_, group)| {
                let end = last(group.last().unwrap());
                let big = end.size.max(p.size);
                same(end, p) && fits(end, p, big)
            })
            .min_by(|(_, a), (_, b)| {
                let dy = |g: &Vec<T>| (last(g.last().unwrap()).y - p.y).abs();
                dy(a).total_cmp(&dy(b))
            })
            .map(|(i, _)| i);
        match best {
            Some(i) => groups[i].push(item),
            None => groups.push(vec![item]),
        }
    }
    groups
}

/// A vertical rule (a table cell border) between the end of one piece and the next.
fn walled(walls: &[(f32, f32, f32)], end: &Piece, p: &Piece) -> bool {
    let middle = p.y + 0.3 * p.size;
    walls.iter().any(|&(x, bottom, top)| {
        x > end.right - 0.5 && x < p.x + 0.5 && bottom <= middle && middle <= top
    })
}

/// `walls` are thin vertical lines as (x, bottom, top): text never joins across one.
pub(super) fn paragraphs(pieces: &[Piece], walls: &[(f32, f32, f32)]) -> Vec<Paragraph> {
    // Same baseline and a small gap: one line. Columns, table cells and side boxes stay
    // apart; the limit matches the one that splits text objects into spans.
    let lines: Vec<Vec<usize>> = chain(
        (0..pieces.len()).collect(),
        |&i| &pieces[i],
        |&i| &pieces[i],
        same_line,
        |end, p, big| {
            let gap = p.x - end.right;
            gap > -0.5 * big && gap < 0.9 * big && !walled(walls, end, p)
        },
    );
    // A list bullet in front of its text stays as it is: bullet and item text each
    // start a paragraph of their own.
    let mut items = std::collections::HashSet::new();
    let mut lines: Vec<Vec<usize>> = join_justified(pieces, lines, walls)
        .into_iter()
        .flat_map(|mut line| {
            let bullet =
                (line.len() > 1 && is_bullet(&pieces[line[0]].text)).then(|| vec![line.remove(0)]);
            if let Some(bullet) = &bullet {
                items.extend([bullet[0], line[0]]);
            }
            bullet.into_iter().chain(std::iter::once(line))
        })
        .collect();
    let metrics = |line: &[usize]| {
        let first = &pieces[line[0]];
        let right = line
            .iter()
            .map(|&i| pieces[i].right)
            .fold(f32::MIN, f32::max);
        let chars: usize = line.iter().map(|&i| pieces[i].text.chars().count()).sum();
        (first.x, right, first.y, first.size, chars)
    };
    lines.sort_by(|a, b| {
        let (a, b) = (metrics(a), metrics(b));
        b.2.total_cmp(&a.2).then(a.0.total_cmp(&b.0))
    });
    // The next line continues a paragraph when it starts at the same left edge right
    // below a full prose line. Short lines (table cells, headings) end a paragraph.
    let mut result: Vec<(Paragraph, f32, f32, usize)> = Vec::new();
    for line in lines {
        let (left, right, y, size, chars) = metrics(&line);
        let open = result
            .iter_mut()
            .rev()
            .take(32)
            .find(|(paragraph, start, end, total)| {
                let (_, last_right, last_y, last_size, last_chars) =
                    metrics(paragraph.last().unwrap());
                !items.contains(&line[0])
                    && similar(last_size, size)
                    && last_y > y
                    && last_y - y <= 1.8 * size
                    && (left - *start).abs() <= 2.0 * size
                    && last_chars >= 20
                    && last_right >= *end - 6.0 * size
                    && *total + chars <= 4_000
            });
        match open {
            Some((paragraph, _, end, total)) => {
                paragraph.push(line);
                *end = end.max(right);
                *total += chars;
            }
            None => result.push((vec![line], left, right, chars)),
        }
    }
    result
        .into_iter()
        .map(|(paragraph, ..)| paragraph)
        .collect()
}

/// A list bullet: one mark such as "▪" or "–" on its own, before the item text.
fn is_bullet(text: &str) -> bool {
    let mark = text.trim();
    mark.chars().count() == 1 && "•▪▫◦‣●○■□·–—-*►▸➢✓✔→".contains(mark)
}

/// Justified text and removed footnote marks leave gaps beyond the line limit. Segments
/// on one baseline with gaps up to two font sizes and at least 30 characters together
/// are one line; short neighbours (such as table header cells) stay apart.
fn join_justified(
    pieces: &[Piece],
    segments: Vec<Vec<usize>>,
    walls: &[(f32, f32, f32)],
) -> Vec<Vec<usize>> {
    let chains = chain(
        segments,
        |s| &pieces[s[0]],
        |s| &pieces[*s.last().unwrap()],
        exact_line,
        |end, p, big| {
            let gap = p.x - end.right;
            gap >= 0. && gap < 2. * big && !walled(walls, end, p)
        },
    );
    let mut lines = Vec::new();
    for chain in chains {
        let chars: usize = chain
            .iter()
            .flatten()
            .map(|&i| pieces[i].text.chars().count())
            .sum();
        if chars >= 30 {
            lines.push(chain.concat());
        } else {
            lines.extend(chain);
        }
    }
    lines
}

/// The text of one line: pieces with a visible gap get a space between them.
pub(super) fn line_text(pieces: &[Piece], line: &[usize]) -> String {
    let mut text = String::new();
    for (n, &i) in line.iter().enumerate() {
        let p = &pieces[i];
        if n > 0 && p.x - pieces[line[n - 1]].right > 0.18 * p.size {
            text.push(' ');
        }
        text.push_str(&p.text);
    }
    text
}

/// The text of a paragraph; a word hyphenated at a line end is joined again.
pub(super) fn text(pieces: &[Piece], paragraph: &Paragraph) -> String {
    let mut text = String::new();
    for line in paragraph {
        let next = line_text(pieces, line);
        let hyphenated = text.ends_with('-')
            && text.chars().rev().nth(1).is_some_and(char::is_alphabetic)
            && next.chars().next().is_some_and(char::is_lowercase);
        if hyphenated {
            text.pop();
        } else if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&next);
    }
    text
}

/// The room of each line: its own width, so lines beside a picture stay short. The last
/// line of a paragraph is usually short and may grow to the line above it.
pub(super) fn rooms(pieces: &[Piece], paragraph: &Paragraph) -> Vec<f32> {
    let right = |line: &Vec<usize>| {
        line.iter()
            .map(|&i| pieces[i].right)
            .fold(f32::MIN, f32::max)
    };
    let mut rooms: Vec<f32> = paragraph
        .iter()
        .map(|line| right(line) - pieces[line[0]].x)
        .collect();
    if let [.., above, last] = paragraph.as_slice() {
        let n = rooms.len() - 1;
        rooms[n] = rooms[n].max(right(above) - pieces[last[0]].x);
    }
    rooms
}

/// A piece of a translation set as one unit: a word, or the part of a word on one side
/// of a style change (a bold name followed by a comma).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Token {
    pub start: usize,
    pub end: usize,
    /// A space precedes it in the text.
    pub spaced: bool,
    /// A line may break before it.
    pub breakable: bool,
    /// The style range it belongs to, if any.
    pub style: Option<usize>,
}

/// Splits a translation into tokens: words, also cut where a style range begins or
/// ends. Japanese, Chinese and Thai are written without spaces and may break between
/// any two characters.
pub(super) fn tokens(text: &str, styles: &[std::ops::Range<usize>]) -> Vec<Token> {
    let unspaced = |c: char| matches!(c, '\u{0e00}'..='\u{0e7f}' | '\u{3000}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}');
    // Closing punctuation never starts a line.
    let closing = |c: char| "、。，．・：；！？）］｝」』】〉》〕".contains(c);
    let style = |at: usize| styles.iter().position(|r| r.contains(&at));
    let mut out: Vec<Token> = Vec::new();
    let (mut space, mut previous) = (false, ' ');
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        let end = i + c.len_utf8();
        // Between two characters of a script without spaces a line may break, also when
        // the paragraph has spaces elsewhere (around a Latin name).
        let between = (unspaced(c) || unspaced(previous)) && !closing(c);
        let joins = out
            .last()
            .is_some_and(|last| last.end == i && !between && style(last.start) == style(i));
        if joins {
            out.last_mut().unwrap().end = end;
        } else {
            let first = out.is_empty();
            out.push(Token {
                start: i,
                end,
                spaced: space && !first,
                breakable: !first && (space || between),
                style: style(i),
            });
        }
        (space, previous) = (false, c);
    }
    out
}

/// Sets tokens (each with its width and the width of the space before it) into lines
/// left to right at one scale for the whole paragraph: the largest scale, at most 1 and
/// at least `min`, at which everything fits. Below `min` whatever is left goes on the
/// last line. Lines break only before breakable tokens. Returns the token range of each
/// line and the scale.
pub(super) fn fill(
    tokens: &[Token],
    width: &[f32],
    space: &[f32],
    rooms: &[f32],
    min: f32,
) -> (Vec<std::ops::Range<usize>>, f32) {
    // Words: runs of tokens without a possible break inside.
    let mut words: Vec<(std::ops::Range<usize>, f32)> = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let gap = if token.spaced { space[i] } else { 0. };
        match words.last_mut() {
            Some((range, w)) if !token.breakable => {
                range.end = i + 1;
                *w += gap + width[i];
            }
            _ => words.push((i..i + 1, width[i])),
        }
    }
    let gap = |range: &std::ops::Range<usize>| {
        if tokens[range.start].spaced {
            space[range.start]
        } else {
            0.
        }
    };
    let set = |scale: f32| -> (Vec<std::ops::Range<usize>>, bool) {
        let mut lines: Vec<std::ops::Range<usize>> = vec![0..0; rooms.len()];
        let (mut line, mut used, mut fits) = (0, 0f32, true);
        let mut started = false;
        for (range, w) in &words {
            loop {
                let next = if started { used + gap(range) + w } else { *w };
                // An empty line takes a word even when it is too wide on its own.
                if !started || next * scale <= rooms[line] || line + 1 == lines.len() {
                    if next * scale > rooms[line] {
                        fits = false;
                    }
                    if !started {
                        lines[line] = range.start..range.start;
                    }
                    lines[line].end = range.end;
                    used = next;
                    started = true;
                    break;
                }
                line += 1;
                started = false;
            }
        }

        for (n, range) in lines.iter_mut().enumerate() {
            if n > line {
                *range = tokens.len()..tokens.len();
            }
        }
        (lines, fits)
    };
    if set(1.).1 {
        return (set(1.).0, 1.);
    }
    let (mut low, mut high) = (min, 1.);
    if !set(low).1 {
        return (set(low).0, low);
    }
    for _ in 0..12 {
        let middle = (low + high) / 2.;
        if set(middle).1 {
            low = middle
        } else {
            high = middle
        }
    }
    (set(low).0, low)
}

/// Every place where `needle` stands in `text` as whole words, case-insensitive.
fn occurrences(text: &str, needle: &str) -> Vec<std::ops::Range<usize>> {
    // Lowercasing can change byte lengths (İ); then positions would not match the
    // text, so search with case as it is.
    let exact = text.to_lowercase().len() != text.len();
    let fold = |s: &str| {
        if exact {
            s.to_owned()
        } else {
            s.to_lowercase()
        }
    };
    let (lower, needle) = (fold(text), fold(needle.trim()));
    if needle.is_empty() {
        return Vec::new();
    }
    // A letter or digit at either end must not continue into a longer word; a bracket
    // ("[3]" right after a year) may touch anything.
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    lower
        .match_indices(&needle)
        .map(|(start, _)| start..start + needle.len())
        .filter(|r| {
            !(word(needle.chars().next()) && word(lower[..r.start].chars().next_back()))
                && !(word(needle.chars().next_back()) && word(lower[r.end..].chars().next()))
                && text.is_char_boundary(r.start)
                && text.is_char_boundary(r.end)
        })
        .collect()
}

/// How often `needle` stands in `text` as whole words.
pub(super) fn count(text: &str, needle: &str) -> usize {
    occurrences(text, needle).len()
}

/// Where a styled part of the original (a bold name, a link) is in the translation:
/// the first of `candidates` found as whole words, case-insensitive, outside `taken`.
/// Of several places the `nth` wins (the same word may occur elsewhere in the paragraph
/// without the style), or the first free one. Failing that, the free words spelled most
/// like a candidate: a name written in another script or with another ending.
pub(super) fn find(
    text: &str,
    candidates: &[String],
    taken: &[std::ops::Range<usize>],
    nth: usize,
) -> Option<std::ops::Range<usize>> {
    let free =
        |r: &std::ops::Range<usize>| !taken.iter().any(|t| t.start < r.end && r.start < t.end);
    candidates
        .iter()
        .find_map(|candidate| {
            let all = occurrences(text, candidate);
            all.get(nth.min(all.len().saturating_sub(1)))
                .filter(|r| free(r))
                .or_else(|| all.iter().find(|r| free(r)))
                .cloned()
        })
        .or_else(|| {
            let spans = words(text);
            candidates
                .iter()
                .filter_map(|candidate| {
                    let needle: String = words(candidate)
                        .iter()
                        .map(|r| latin(&candidate[r.clone()]))
                        .collect();
                    let n = words(candidate).len();
                    if needle.chars().count() < 6 || n > spans.len() {
                        return None;
                    }
                    spans
                        .windows(n)
                        .map(|w| w[0].start..w[n - 1].end)
                        .filter(|r| free(r))
                        .map(|r| {
                            let found: String = words(&text[r.clone()])
                                .iter()
                                .map(|w| latin(&text[r.start..][w.clone()]))
                                .collect();
                            (likeness(&needle, &found), r)
                        })
                        .min_by(|a, b| b.0.total_cmp(&a.0))
                })
                .filter(|(score, _)| *score >= 0.6)
                .min_by(|a, b| b.0.total_cmp(&a.0))
                .map(|(_, r)| r)
        })
}

/// The byte ranges of the words (letters and digits) in `text`.
fn words(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut spans: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        match spans.last_mut() {
            Some(last) if c.is_alphanumeric() && last.end == i => last.end = end,
            _ if c.is_alphanumeric() => spans.push(i..end),
            _ => {}
        }
    }
    spans
}

/// A word in lower-case Latin letters, so a name compares with its Cyrillic or Greek spelling.
fn latin(word: &str) -> String {
    let mut out = String::new();
    for c in word.to_lowercase().chars() {
        out.push_str(match c {
            'а' | 'α' | 'ά' => "a",
            'б' | 'β' => "b",
            'в' => "v",
            'г' | 'ґ' | 'γ' => "g",
            'д' | 'δ' => "d",
            'е' | 'є' | 'э' | 'ε' | 'έ' => "e",
            'ё' => "yo",
            'ж' => "zh",
            'з' | 'ζ' => "z",
            'и' | 'і' | 'ї' | 'й' | 'ι' | 'ί' | 'η' | 'ή' => "i",
            'к' | 'κ' => "k",
            'л' | 'λ' => "l",
            'м' | 'μ' => "m",
            'н' | 'ν' => "n",
            'о' | 'ο' | 'ό' | 'ω' | 'ώ' => "o",
            'п' | 'π' => "p",
            'р' | 'ρ' => "r",
            'с' | 'σ' | 'ς' => "s",
            'т' | 'τ' => "t",
            'у' | 'υ' | 'ύ' => "u",
            'ф' | 'φ' => "f",
            'х' | 'χ' => "h",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "sht",
            'ъ' => "a",
            'ы' => "y",
            'ь' => "",
            'ю' => "yu",
            'я' => "ya",
            'θ' => "th",
            'ξ' => "x",
            'ψ' => "ps",
            _ => {
                out.push(c);
                continue;
            }
        });
    }
    out
}

/// How alike two spellings are: the share of letter pairs they have in common (0 to 1).
fn likeness(a: &str, b: &str) -> f32 {
    let pairs = |s: &str| {
        let chars: Vec<char> = s.chars().collect();
        chars.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>()
    };
    let (a, mut b) = (pairs(a), pairs(b));
    let total = a.len() + b.len();
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let common = a
        .iter()
        .filter(|p| {
            b.iter()
                .position(|q| q == *p)
                .map(|i| b.swap_remove(i))
                .is_some()
        })
        .count();
    2.0 * common as f32 / total as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    fn piece(text: &str, x: f32, y: f32, size: f32) -> Piece {
        // About half an em per character is close enough for these layouts.
        let right = x + text.chars().count() as f32 * size * 0.5;
        Piece {
            text: text.into(),
            x,
            y,
            right,
            size,
        }
    }
    #[test]
    fn links_and_wrapped_lines_form_one_paragraph() {
        // "Die Partei ist eine der [größten] Oppositionsparteien in" / "Aserbaidschan."
        let a = piece("Die Partei ist eine der", 50., 700., 10.);
        let link = piece("größten", a.right + 2.5, 700., 10.);
        let b = piece("Oppositionsparteien in", link.right + 2.5, 700., 10.);
        let c = piece("Aserbaidschan.", 50., 686., 10.);
        let pieces = vec![c, b, a, link];
        let found = paragraphs(&pieces, &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(
            text(&pieces, &found[0]),
            "Die Partei ist eine der größten Oppositionsparteien in Aserbaidschan."
        );
    }
    #[test]
    fn list_bullets_stay_apart_and_each_item_is_a_paragraph() {
        let mut pieces = Vec::new();
        for (i, item) in ["4,7 Billionen USD (3.)", "6,0 Billionen USD (6.)"]
            .iter()
            .enumerate()
        {
            let y = 700. - 11. * i as f32;
            let bullet = piece("▪", 480., y, 6.8);
            pieces.push(piece(item, bullet.right + 2.5, y, 6.8));
            pieces.push(bullet);
        }
        // A wrapped item continues on the next line, at the item's left edge.
        pieces.push(piece("und noch mehr", pieces[0].x, 700. - 22., 6.8));
        let mut found: Vec<String> = paragraphs(&pieces, &[])
            .iter()
            .map(|p| text(&pieces, p))
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                "4,7 Billionen USD (3.)",
                "6,0 Billionen USD (6.) und noch mehr",
                "▪",
                "▪"
            ]
        );
    }
    #[test]
    fn glyph_fallbacks_inside_a_word_join_without_spaces() {
        // Chrome sets "ə" in a fallback font: "Ə" "bülf" "ə" "z" are separate pieces.
        let mut x = 50.;
        let mut pieces = Vec::new();
        for part in ["Ə", "bülf", "ə", "z"] {
            let p = piece(part, x, 700., 10.);
            x = p.right;
            pieces.push(p);
        }
        let found = paragraphs(&pieces, &[]);
        assert_eq!(text(&pieces, &found[0]), "Əbülfəz");
    }
    #[test]
    fn columns_table_cells_and_headings_stay_apart() {
        let pieces = vec![
            // Two columns on the same baselines, far apart.
            piece("Linke Spalte mit genug Fließtext hier", 50., 700., 10.),
            piece("Rechte Spalte mit genug Fließtext da", 400., 700., 10.),
            piece("weiter links", 50., 686., 10.),
            piece("weiter rechts", 400., 686., 10.),
            // A column of short table cells.
            piece("Preis", 50., 500., 10.),
            piece("Menge", 50., 486., 10.),
            // A heading above a paragraph, set larger.
            piece("Geschichte", 50., 400., 16.),
            piece("Die Front wurde 1989 gegründet und", 50., 380., 10.),
        ];
        let found: Vec<String> = paragraphs(&pieces, &[])
            .iter()
            .map(|p| text(&pieces, p))
            .collect();
        assert!(found.contains(&"Linke Spalte mit genug Fließtext hier weiter links".into()));
        assert!(found.contains(&"Rechte Spalte mit genug Fließtext da weiter rechts".into()));
        for alone in [
            "Preis",
            "Menge",
            "Geschichte",
            "Die Front wurde 1989 gegründet und",
        ] {
            assert!(found.contains(&alone.to_string()), "{found:?}");
        }
    }
    #[test]
    fn justified_lines_join_but_two_close_table_cells_do_not() {
        // Justified: every word is a piece, gaps of 1.3 font sizes.
        let mut x = 50.;
        let mut pieces = Vec::new();
        for word in [
            "Xalq",
            "Cəbhəsi",
            "Partiyası",
            "ist",
            "eine",
            "der",
            "größten",
        ] {
            let p = piece(word, x, 700., 10.);
            x = p.right + 13.;
            pieces.push(p);
        }
        // A smaller caption of a side box next to a prose line, slightly lower.
        let prose = piece(
            "demokratischen Wahlen 1992 wurde sie zur Regierungspartei",
            36.,
            643.,
            12.,
        );
        let caption = piece("Parteilogo", prose.right + 21., 639.4, 10.);
        pieces.extend([prose, caption]);
        // Table header cells with the same gap.
        let quantity = piece("Quantity", 50., 500., 10.);
        let vat = piece("VAT", quantity.right + 13., 500., 10.);
        pieces.extend([quantity, vat]);
        let found: Vec<String> = paragraphs(&pieces, &[])
            .iter()
            .map(|p| text(&pieces, p))
            .collect();
        assert!(
            found.contains(&"Xalq Cəbhəsi Partiyası ist eine der größten".into()),
            "{found:?}"
        );
        assert!(
            found.contains(&"Quantity".into()) && found.contains(&"VAT".into()),
            "{found:?}"
        );
        assert!(found.contains(&"Parteilogo".into()), "{found:?}");
    }
    #[test]
    fn hyphenated_words_are_joined_across_lines() {
        let pieces = vec![
            piece("Die Volksfront ist eine Oppositions-", 50., 700., 10.),
            piece("partei.", 50., 686., 10.),
        ];
        assert_eq!(
            text(&pieces, &paragraphs(&pieces, &[])[0]),
            "Die Volksfront ist eine Oppositionspartei."
        );
    }
    #[test]
    fn lines_beside_a_picture_keep_their_width_and_the_last_line_may_grow() {
        let pieces = vec![
            piece("Eine lange Zeile neben einem Bild", 50., 700., 10.),
            piece("und noch eine Zeile neben dem Bild", 50., 686., 10.),
            piece("Kurz", 50., 672., 10.),
        ];
        let paragraph = &paragraphs(&pieces, &[])[0];
        let rooms = rooms(&pieces, paragraph);
        assert_eq!(rooms[0], pieces[0].right - 50.);
        assert_eq!(rooms[1], pieces[1].right - 50.);
        assert_eq!(rooms[2], rooms[1]);
    }
    #[test]
    fn a_table_cell_border_keeps_label_and_value_apart() {
        // Label and value of a table row: same size, a gap a justified line could have.
        let piece = |text: &str, x: f32, right: f32| Piece {
            text: text.into(),
            x,
            right,
            y: 270.,
            size: 9.2,
        };
        let pieces = [
            piece("Bevölkerungsentwicklung", 378.7, 466.8),
            piece("▼ −0,13 % (2025) pro Jahr gerechnet", 475.9, 560.),
        ];
        assert_eq!(paragraphs(&pieces, &[]).len(), 1);
        assert_eq!(paragraphs(&pieces, &[(471.2, 36., 560.)]).len(), 2);
        // A rule elsewhere on the page does not matter.
        assert_eq!(
            paragraphs(&pieces, &[(471.2, 300., 560.), (300., 36., 560.)]).len(),
            1
        );
    }
    #[test]
    fn paragraphs_are_set_at_one_scale_and_keep_every_word() {
        let text = "jeden dwa trzy cztery pięć sześć siedem osiem";
        let tokens = tokens(text, &[]);
        let width: Vec<f32> = tokens
            .iter()
            .map(|t| text[t.start..t.end].chars().count() as f32 * 5.)
            .collect();
        let space = vec![5.; tokens.len()];
        let line = |r: &std::ops::Range<usize>| {
            r.clone()
                .map(|i| text[tokens[i].start..tokens[i].end].to_string())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let size = |r: &std::ops::Range<usize>| line(r).chars().count() as f32 * 5.;
        let all = |lines: &[std::ops::Range<usize>]| {
            lines
                .iter()
                .map(line)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        // Fits at full size: lines filled left to right, the last one stays short.
        let (lines, scale) = fill(&tokens, &width, &space, &[100., 100., 100.], 0.3);
        assert_eq!((scale, all(&lines).as_str()), (1., text));
        assert!(lines.iter().all(|l| size(l) <= 100.), "{lines:?}");
        // Too long for two lines: one smaller scale for all, every line within its room.
        let (lines, scale) = fill(&tokens, &width, &space, &[100., 60.], 0.3);
        assert!((0.3..1.).contains(&scale), "{scale}");
        assert_eq!(all(&lines), text);
        assert!(
            lines
                .iter()
                .zip([100., 60.])
                .all(|(l, r)| size(l) * scale <= r)
        );
        // Even the smallest scale is too large: the rest goes on the last line.
        let (lines, scale) = fill(&tokens, &width, &space, &[20.], 0.3);
        assert_eq!((lines.len(), scale, all(&lines).as_str()), (1, 0.3, text));
        // Scripts without spaces break between characters, also next to a Latin name,
        // but not before closing punctuation.
        assert_eq!(super::tokens("日本語の文章です", &[]).len(), 8);
        let mixed = "日本語 Ilham Aliyev です。";
        let parts = super::tokens(mixed, &[]);
        let words: Vec<_> = parts.iter().map(|t| &mixed[t.start..t.end]).collect();
        assert_eq!(words, ["日", "本", "語", "Ilham", "Aliyev", "で", "す。"]);
        assert!(parts[1].breakable && parts[3].breakable && parts[6].breakable);
        assert_eq!(super::tokens("tak", &[]).len(), 1);
    }
    #[test]
    fn styled_parts_are_found_and_split_off_their_punctuation() {
        let text = "Partia Frontu Ludowego Azerbejdżanu, (azer. Azərbaycan Xalq) jest partią.";
        let bold = find(
            text,
            &[
                "Front Ludowy".into(),
                "partia frontu ludowego azerbejdżanu".into(),
            ],
            &[],
            0,
        )
        .unwrap();
        assert_eq!(&text[bold.clone()], "Partia Frontu Ludowego Azerbejdżanu");
        // A dotted capital İ changes length when lowercased: search with case instead.
        let name = "Prezydent İlham Alijew powiedział";
        assert_eq!(find(name, &["İlham Alijew".into()], &[], 0), Some(10..23));
        // The same occurrence as in the original wins.
        let nth = count("Die Stadt Berlin und", "Berlin");
        assert_eq!(nth, 1);
        assert_eq!(
            find(
                "Wielkie miasto Berlin i Berlin",
                &["berlin".into()],
                &[],
                nth
            ),
            Some(24..30)
        );
        // A name spelled in Cyrillic, or with a case ending, is found by its letters.
        let bg = "Едва през XVI век се появи наименованието „Теучланд“ за земите.";
        let range = find(bg, &["„Тевтония“".into(), "„Teutschland“".into()], &[], 0).unwrap();
        assert_eq!(&bg[range], "Теучланд");
        // Of equally alike places the first wins.
        let twice = "„Теучланд“ и „Теучланд“";
        assert_eq!(find(twice, &["Teutschland".into()], &[], 0), Some(3..19));
        let pl = "Partia jest w Azerbejdżanie.";
        let range = find(pl, &["Azerbejdżan".into()], &[], 0).unwrap();
        assert_eq!(&pl[range], "Azerbejdżanie");
        // Unlike words and short ones are not styled.
        assert_eq!(find(bg, &["Reich".into(), "Империя".into()], &[], 0), None);
        assert_eq!(find("Der Baum", &["Raum".into()], &[], 0), None);
        // A footnote mark may touch the word before it.
        assert_eq!(find("w 1992[3] roku", &["[3]".into()], &[], 0), Some(6..9));
        // Whole words only, and not twice.
        assert_eq!(find(text, &["parti".into()], &[], 0), None);
        assert_eq!(
            find(
                text,
                &["Partia Frontu".into()],
                std::slice::from_ref(&bold),
                0
            ),
            None
        );
        let tokens = tokens(text, &[bold]);
        let comma = tokens
            .iter()
            .find(|t| &text[t.start..t.end] == ",")
            .unwrap();
        assert!(!comma.breakable && !comma.spaced && comma.style.is_none());
        assert_eq!(tokens[3].style, Some(0));
        assert!(tokens[1].spaced && tokens[1].breakable);
    }
}

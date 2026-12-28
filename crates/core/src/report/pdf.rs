//! Desenho do relatório em PDF A4.
//!
//! Usa a Helvetica, que todo leitor de PDF já tem, com a codificação WinAnsi, que cobre os
//! quatro idiomas. Assim não é preciso embutir fontes, e o texto continua pesquisável.

use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str, TextStr};

use super::{Document, Field, GENERATOR, Section, Table};
use crate::i18n::Language;

const PAGE: (f32, f32) = (595.0, 842.0);
const MARGIN: f32 = 42.0;
const WIDTH: f32 = PAGE.0 - 2.0 * MARGIN;
/// Abaixo disto fica o rodapé.
const BOTTOM: f32 = 56.0;
const MIN_LABEL: f32 = 88.0;
const GAP: f32 = 16.0;
const BODY: f32 = 9.0;
const LINE: f32 = 12.5;

type Color = [f32; 3];
const INK: Color = [0.10, 0.12, 0.15];
const MUTED: Color = [0.42, 0.45, 0.50];
const ACCENT: Color = [0.08, 0.38, 0.69];
const SHADE: Color = [0.94, 0.95, 0.97];

#[derive(Clone, Copy, PartialEq)]
enum Font {
    Regular,
    Bold,
}

/// Larguras da Helvetica (AFM), de 0x20 a 0x7E, em milésimos do corpo.
const REGULAR: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556,
    556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278,
    500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469,
    556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500,
    278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
const BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556,
    556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278,
    556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584,
    556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556,
    333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];

/// Byte WinAnsi de um caractere; `?` se a codificação não o tiver.
fn encode(c: char) -> u8 {
    match c {
        ' '..='~' | '\u{A0}'..='\u{FF}' => c as u8,
        '…' => 0x85,
        'Œ' => 0x8C,
        'œ' => 0x9C,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '–' => 0x96,
        '—' => 0x97,
        _ => b'?',
    }
}

/// Se o caractere existe na codificação.
#[cfg(test)]
pub(crate) fn supports(c: char) -> bool {
    c == '?' || encode(c) != b'?'
}

/// Letra sem acento, que tem a mesma largura da acentuada na Helvetica.
fn base_letter(c: char) -> char {
    match c {
        'À'..='Å' => 'A',
        'Ç' => 'C',
        'È'..='Ë' => 'E',
        'Ì'..='Ï' => 'I',
        'Ñ' => 'N',
        'Ò'..='Ö' => 'O',
        'Ù'..='Ü' => 'U',
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        // Mesma largura de "+", "*" e "?" respectivamente.
        '×' | '÷' => '+',
        '°' => '*',
        ' '..='~' => c,
        _ => '?',
    }
}

fn width(text: &str, font: Font, size: f32) -> f32 {
    let table = if font == Font::Bold { &BOLD } else { &REGULAR };
    let units: u32 = text
        .chars()
        .map(|c| match c {
            'ß' => 611,
            'œ' => 944,
            'Œ' => 1000,
            _ => u32::from(table[base_letter(c) as usize - 0x20]),
        })
        .sum();
    units as f32 * size / 1000.0
}

/// Quebra em linhas que cabem em `max`, partindo palavras maiores que a linha.
fn wrap(text: &str, font: Font, size: f32, max: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("começa com uma linha");
        let joined = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if width(&joined, font, size) <= max {
            *line = joined;
            continue;
        }
        if !line.is_empty() {
            lines.push(String::new());
        }
        for c in word.chars() {
            let line = lines.last_mut().expect("começa com uma linha");
            if !line.is_empty() && width(&format!("{line}{c}"), font, size) > max {
                lines.push(c.to_string());
            } else {
                line.push(c);
            }
        }
    }
    lines
}

struct Canvas {
    pages: Vec<Content>,
    y: f32,
}

impl Canvas {
    fn new() -> Self {
        Self { pages: vec![Content::new()], y: PAGE.1 - MARGIN }
    }

    fn page(&mut self) -> &mut Content {
        self.pages.last_mut().expect("sempre há uma página")
    }

    /// Garante `height` livre, abrindo outra página se preciso. Devolve se abriu.
    fn reserve(&mut self, height: f32) -> bool {
        if self.y - height >= BOTTOM {
            return false;
        }
        self.pages.push(Content::new());
        self.y = PAGE.1 - MARGIN;
        true
    }

    fn text(&mut self, x: f32, y: f32, text: &str, font: Font, size: f32, color: Color) {
        draw_text(self.page(), x, y, text, font, size, color);
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        let c = self.page();
        c.set_fill_rgb(color[0], color[1], color[2]);
        c.rect(x, y, w, h);
        c.fill_nonzero();
    }

    fn paragraph(&mut self, text: &str, size: f32, color: Color) {
        for line in wrap(text, Font::Regular, size, WIDTH) {
            self.reserve(size + 3.0);
            self.y -= size + 3.0;
            self.text(MARGIN, self.y, &line, Font::Regular, size, color);
        }
    }

    fn section(&mut self, s: &Section) {
        // O título não pode ficar sozinho no fim da página.
        self.reserve(70.0);
        self.y -= 26.0;
        self.text(MARGIN, self.y, &s.title, Font::Bold, 13.0, ACCENT);
        self.y -= 6.0;
        self.rect(MARGIN, self.y, WIDTH, 0.8, ACCENT);
        self.y -= 5.0;
        self.fields(&s.fields);
        for table in &s.tables {
            self.table(table);
        }
        for (labels, reason) in s.missing() {
            self.paragraph(&t!("N/A em {0}: {1}.", labels, reason.to_owned()).to_string(), 7.5, MUTED);
        }
        for note in &s.notes {
            self.paragraph(note, BODY, INK);
        }
    }

    /// Dois campos por linha quando ambos cabem; valores longos ocupam a largura toda.
    fn fields(&mut self, fields: &[Field]) {
        let half = (WIDTH - GAP) / 2.0;
        // Há rótulos mais longos em alguns idiomas.
        let label =
            fields.iter().map(|f| width(&f.label, Font::Regular, BODY) + 8.0).fold(MIN_LABEL, f32::max);
        let fits = |f: &Field| width(value_of(f), Font::Bold, BODY) <= half - label;
        let mut i = 0;
        while i < fields.len() {
            let pair = fits(&fields[i]) && fields.get(i + 1).is_some_and(fits);
            if pair {
                self.reserve(LINE);
                self.y -= LINE;
                self.field_line(MARGIN, label, &fields[i], value_of(&fields[i]), true);
                self.field_line(MARGIN + half + GAP, label, &fields[i + 1], value_of(&fields[i + 1]), true);
                i += 2;
            } else {
                let lines = wrap(value_of(&fields[i]), Font::Bold, BODY, WIDTH - label);
                for (n, line) in lines.iter().enumerate() {
                    self.reserve(LINE);
                    self.y -= LINE;
                    self.field_line(MARGIN, label, &fields[i], line, n == 0);
                }
                i += 1;
            }
        }
        self.y -= 4.0;
    }

    fn field_line(&mut self, x: f32, label: f32, f: &Field, value: &str, with_label: bool) {
        let y = self.y;
        if with_label {
            self.text(x, y, &f.label, Font::Regular, BODY, MUTED);
        }
        let (font, color) = if f.value.is_ok() { (Font::Bold, INK) } else { (Font::Regular, MUTED) };
        self.text(x + label, y, value, font, BODY, color);
    }

    fn table(&mut self, t: &Table) {
        const PAD: f32 = 5.0;
        const SIZE: f32 = 8.5;
        const ROW: f32 = 13.0;
        let columns = t.headers.len();
        // Largura natural de cada coluna, depois ajustada para somar a largura da página.
        let mut widths: Vec<f32> = (0..columns)
            .map(|c| {
                let cells = t.rows.iter().filter_map(|r| r.get(c)).map(|s| width(s, Font::Regular, SIZE));
                cells.fold(width(t.headers[c], Font::Bold, SIZE), f32::max) + 2.0 * PAD
            })
            .collect();
        let natural: f32 = widths.iter().sum();
        if natural > WIDTH {
            widths.iter_mut().for_each(|w| *w *= WIDTH / natural);
        } else {
            let extra = (WIDTH - natural) / columns as f32;
            widths.iter_mut().for_each(|w| *w += extra);
        }

        let row = |canvas: &mut Self, cells: &[Vec<String>], header: bool, shaded: bool| {
            let height = cells.iter().map(Vec::len).max().unwrap_or(1) as f32 * (ROW - 2.0) + 2.0;
            if header || shaded {
                canvas.rect(MARGIN, canvas.y - height, WIDTH, height, SHADE);
            }
            let (font, color) = if header { (Font::Bold, INK) } else { (Font::Regular, INK) };
            let mut x = MARGIN;
            for (c, lines) in cells.iter().enumerate() {
                for (n, line) in lines.iter().enumerate() {
                    let left = if c < t.text_columns {
                        x + PAD
                    } else {
                        x + widths[c] - PAD - width(line, font, SIZE)
                    };
                    let y = canvas.y - 9.5 - n as f32 * (ROW - 2.0);
                    canvas.text(left, y, line, font, SIZE, color);
                }
                x += widths[c];
            }
            canvas.y -= height;
        };
        let split = |cells: &mut dyn Iterator<Item = &str>, font: Font| -> Vec<Vec<String>> {
            cells.zip(&widths).map(|(s, w)| wrap(s, font, SIZE, w - 2.0 * PAD)).collect()
        };

        let header = split(&mut t.headers.iter().copied(), Font::Bold);
        self.y -= 4.0;
        // Tabelas curtas não se dividem entre páginas; as longas repetem o cabeçalho.
        let total = ROW * (t.rows.len() + 1) as f32;
        self.reserve(if total <= 260.0 { total } else { ROW * 3.0 });
        row(self, &header, true, false);
        for (n, cells) in t.rows.iter().enumerate() {
            let cells = split(&mut cells.iter().map(String::as_str), Font::Regular);
            let height = cells.iter().map(Vec::len).max().unwrap_or(1) as f32 * ROW;
            if self.reserve(height) {
                row(self, &header, true, false);
            }
            row(self, &cells, false, n % 2 == 1);
        }
        self.y -= 4.0;
    }
}

fn value_of(f: &Field) -> &str {
    f.value.as_deref().unwrap_or("N/A")
}

fn draw_text(c: &mut Content, x: f32, y: f32, text: &str, font: Font, size: f32, color: Color) {
    let bytes: Vec<u8> = text.chars().map(encode).collect();
    c.begin_text();
    c.set_fill_rgb(color[0], color[1], color[2]);
    c.set_font(Name(if font == Font::Bold { b"F2" } else { b"F1" }), size);
    c.next_line(x, y);
    c.show(Str(&bytes));
    c.end_text();
}

pub fn to_pdf(doc: &Document) -> Vec<u8> {
    let mut canvas = Canvas::new();
    canvas.y -= 18.0;
    canvas.text(MARGIN, canvas.y, &doc.title, Font::Bold, 20.0, INK);
    canvas.y -= 15.0;
    canvas.text(MARGIN, canvas.y, &doc.subtitle, Font::Regular, BODY, MUTED);
    for section in &doc.sections {
        canvas.section(section);
    }

    let (catalog, tree, regular, bold, info) =
        (Ref::new(1), Ref::new(2), Ref::new(3), Ref::new(4), Ref::new(5));
    let page_ref = |i: usize| Ref::new(6 + 2 * i as i32);
    let content_ref = |i: usize| Ref::new(7 + 2 * i as i32);
    let count = canvas.pages.len();

    let mut pdf = Pdf::new();
    pdf.catalog(catalog).pages(tree).lang(TextStr(if doc.language == Language::Portuguese {
        "pt-BR"
    } else {
        doc.language.code()
    }));
    pdf.pages(tree).kids((0..count).map(page_ref)).count(count as i32);
    for (id, name) in [(regular, &b"Helvetica"[..]), (bold, b"Helvetica-Bold")] {
        pdf.type1_font(id).base_font(Name(name)).encoding_predefined(Name(b"WinAnsiEncoding"));
    }
    pdf.document_info(info).title(TextStr(&doc.title)).producer(TextStr(GENERATOR));
    for (i, mut content) in canvas.pages.into_iter().enumerate() {
        let number = t!("Página {0} de {1}", i + 1, count).render(doc.language);
        let x = PAGE.0 - MARGIN - width(&number, Font::Regular, 8.0);
        draw_text(&mut content, MARGIN, 32.0, GENERATOR, Font::Regular, 8.0, MUTED);
        draw_text(&mut content, x, 32.0, &number, Font::Regular, 8.0, MUTED);
        pdf.stream(content_ref(i), &content.finish());

        let mut page = pdf.page(page_ref(i));
        page.media_box(Rect::new(0.0, 0.0, PAGE.0, PAGE.1)).parent(tree).contents(content_ref(i));
        page.resources().fonts().pair(Name(b"F1"), regular).pair(Name(b"F2"), bold);
        page.finish();
    }
    pdf.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_inside_the_limit_without_losing_text() {
        let text = "uma frase comum e umaPalavraGrandeDemaisParaCaberEmUmaLinhaSó aqui";
        let lines = wrap(text, Font::Regular, 9.0, 90.0);
        assert!(lines.len() > 2);
        assert!(lines.iter().all(|l| width(l, Font::Regular, 9.0) <= 90.0));
        let squash = |s: &str| s.replace(' ', "");
        assert_eq!(squash(&lines.concat()), squash(text));
    }

    #[test]
    fn accents_are_encodable() {
        for c in "áàâãçéêíóôõúüÁÇÉÕ°×÷–œŒßÄÖÜ".chars() {
            assert_ne!(encode(c), b'?', "{c}");
        }
        // Fora da codificação: não pode entrar em pânico.
        assert_eq!(encode('漢'), b'?');
        assert!(width("漢", Font::Bold, 9.0) > 0.0);
    }

    #[test]
    fn long_reports_get_more_pages() {
        let table = Table {
            headers: vec!["A", "B"],
            rows: vec![vec!["sensor".into(), "1".into()]; 200],
            text_columns: 1,
        };
        let section =
            Section { title: "T".into(), fields: vec![], tables: vec![table], notes: vec!["nota".into()] };
        let doc = Document {
            language: Language::Portuguese,
            title: "R".into(),
            subtitle: "s".into(),
            sections: vec![section],
        };
        let pdf = to_pdf(&doc);
        assert!(pdf.starts_with(b"%PDF-"));
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Count 4"), "número de páginas inesperado");
    }
}

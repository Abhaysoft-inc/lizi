//! Turns OCR words (with positions) into table rows. No model call, so it's fast
//! and never invents numbers.

use crate::types::OcrWord;

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

#[derive(Clone, Debug)]
struct Cell {
    text: String,
    x0: f32,
    x1: f32,
}

/// Groups words into visual rows, then splits each row into cells at large gaps.
fn rows_of_cells(words: &[OcrWord]) -> Vec<Vec<Cell>> {
    if words.is_empty() {
        return vec![];
    }
    let mh = median(words.iter().map(|w| w.h).collect()).max(4.0);
    let mut ws: Vec<&OcrWord> = words.iter().collect();
    ws.sort_by(|a, b| (a.y + a.h / 2.0).partial_cmp(&(b.y + b.h / 2.0)).unwrap());

    // 1. Cluster by vertical centre.
    let mut rows: Vec<Vec<&OcrWord>> = vec![];
    let mut cur_y = f32::MIN;
    for w in ws {
        let cy = w.y + w.h / 2.0;
        if rows.is_empty() || (cy - cur_y).abs() > mh * 0.6 {
            rows.push(vec![w]);
            cur_y = cy;
        } else {
            rows.last_mut().unwrap().push(w);
        }
    }

    // 2. Split each row into cells where the horizontal gap is big.
    let gap = (mh * 1.2).max(12.0);
    rows.into_iter()
        .map(|mut r| {
            r.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap());
            let mut cells: Vec<Cell> = vec![];
            for w in r {
                match cells.last_mut() {
                    Some(c) if w.x - c.x1 <= gap => {
                        c.text.push(' ');
                        c.text.push_str(&w.text);
                        c.x1 = c.x1.max(w.x + w.w);
                    }
                    _ => cells.push(Cell { text: w.text.clone(), x0: w.x, x1: w.x + w.w }),
                }
            }
            cells
        })
        .collect()
}

/// Finds the biggest block of consecutive multi-cell rows and aligns it into columns.
pub fn extract(words: &[OcrWord]) -> Option<Vec<Vec<String>>> {
    let rows = rows_of_cells(words);

    // Largest run of consecutive rows with >= 2 cells.
    let (mut best, mut start) = ((0usize, 0usize), None::<usize>);
    for i in 0..=rows.len() {
        let multi = i < rows.len() && rows[i].len() >= 2;
        match (multi, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                if i - s > best.1 - best.0 {
                    best = (s, i);
                }
                start = None;
            }
            _ => {}
        }
    }
    let block = &rows[best.0..best.1];
    if block.len() < 2 {
        return None;
    }

    // Column template = the row with the most cells.
    let template = block.iter().max_by_key(|r| r.len())?.clone();
    let ncols = template.len();
    if block.len() == 2 && ncols < 3 {
        return None;
    }

    let out: Vec<Vec<String>> = block
        .iter()
        .map(|r| {
            let mut row = vec![String::new(); ncols];
            for c in r {
                // Column with the largest horizontal overlap, else nearest centre.
                let ccen = (c.x0 + c.x1) / 2.0;
                let col = (0..ncols)
                    .max_by(|&a, &b| {
                        let score = |i: usize| {
                            let t = &template[i];
                            let ov = (c.x1.min(t.x1) - c.x0.max(t.x0)).max(0.0);
                            ov * 1000.0 - (ccen - (t.x0 + t.x1) / 2.0).abs()
                        };
                        score(a).partial_cmp(&score(b)).unwrap()
                    })
                    .unwrap();
                if !row[col].is_empty() {
                    row[col].push(' ');
                }
                row[col].push_str(&c.text);
            }
            row
        })
        .collect();

    // Reject prose paragraphs / two-column articles posing as a table.
    let non_empty_cells: Vec<&String> = out.iter().flatten().filter(|c| !c.is_empty()).collect();
    if non_empty_cells.is_empty() {
        return None;
    }
    let total_words: usize = non_empty_cells.iter().map(|c| c.split_whitespace().count()).sum();
    if total_words as f32 / non_empty_cells.len() as f32 > 7.5 {
        return None;
    }
    let populated_rows = out.iter().filter(|r| r.iter().filter(|c| !c.is_empty()).count() >= 2).count();
    if populated_rows < 2 {
        return None;
    }
    Some(out)
}

/// Parses "1,234.5", "(120)", "12%" etc. as numbers for Excel.
pub fn as_number(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let neg = t.starts_with('(') && t.ends_with(')');
    let cleaned: String = t
        .trim_matches(|c| c == '(' || c == ')')
        .chars()
        .filter(|c| !matches!(c, ',' | '₹' | '$' | ' '))
        .collect();
    let (cleaned, pct) = match cleaned.strip_suffix('%') {
        Some(c) => (c.to_string(), true),
        None => (cleaned, false),
    };
    let v: f64 = cleaned.parse().ok()?;
    let v = if neg { -v } else { v };
    Some(if pct { v / 100.0 } else { v })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(t: &str, x: f32, y: f32) -> OcrWord {
        OcrWord { text: t.into(), x, y, w: t.len() as f32 * 8.0, h: 14.0 }
    }

    #[test]
    fn simple_table() {
        let words = vec![
            w("Annual", 10.0, 0.0),
            w("Report", 70.0, 0.0), // title row: one cell
            w("Year", 10.0, 40.0),
            w("Revenue", 200.0, 40.0),
            w("Profit", 350.0, 40.0),
            w("2024", 10.0, 60.0),
            w("1,200", 210.0, 61.0),
            w("300", 360.0, 60.0),
            w("2025", 10.0, 80.0),
            w("1,450", 210.0, 80.0),
            w("(20)", 360.0, 81.0),
        ];
        let t = extract(&words).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t[0], vec!["Year", "Revenue", "Profit"]);
        assert_eq!(t[2], vec!["2025", "1,450", "(20)"]);
        assert_eq!(as_number("1,450"), Some(1450.0));
        assert_eq!(as_number("(20)"), Some(-20.0));
        assert_eq!(as_number("12%"), Some(0.12));
        assert_eq!(as_number("Year"), None);

        // Two lines of two-column prose shouldn't trigger table extraction.
        let prose = vec![
            w("Introduction", 10.0, 10.0),
            w("Abstract", 300.0, 10.0),
            w("Summary", 10.0, 30.0),
            w("Conclusion", 300.0, 30.0),
        ];
        assert!(extract(&prose).is_none());
    }
}

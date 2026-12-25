//! Where tables lie on a page, and which lines make up a cell.

use hayro_interpret::kurbo::Rect;

use super::lines::Line;
use super::page_content::{DrawingKind, PageContent};

/// How far the ends of two rules of one table may be apart.
const SAME_END: f64 = 4.0;

/// How much of a table's width its words fill at most. Two columns of running text fill nearly all.
const FULLEST: f64 = 0.8;

#[derive(Debug, Clone)]
pub(super) struct Table {
    pub area: Rect,
    /// The heights of the lines drawn across it, from top to bottom, each with where it begins and ends.
    rules: Vec<Rect>,
}

/// The straight lines drawn across the page, from top to bottom.
pub(super) fn rules(page: &PageContent) -> Vec<Rect> {
    let mut rules: Vec<Rect> = Vec::new();
    for drawing in &page.drawings {
        let area = drawing.area;
        if drawing.kind == DrawingKind::Picture || area.width() < 15.0 {
            continue;
        }
        if area.height() <= 2.0 {
            rules.push(area);
        } else if drawing.kind == DrawingKind::Lines {
            // The box around a cell or a table.
            rules.push(Rect::new(area.x0, area.y0, area.x1, area.y0));
            rules.push(Rect::new(area.x0, area.y1, area.x1, area.y1));
        }
    }
    rules.sort_by(|a, b| a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0)));
    // Pieces that touch are one line, such as the lower borders of the cells of a row.
    let mut joined: Vec<Rect> = Vec::new();
    for rule in rules {
        let same = joined.iter_mut().rev().take(40).find(|other| {
            (other.y0 - rule.y0).abs() < 1.5
                && rule.x0 <= other.x1 + 3.0
                && rule.x1 >= other.x0 - 3.0
        });
        match same {
            Some(other) => *other = other.union(rule),
            None => joined.push(rule),
        }
    }
    joined
}

pub(super) fn tables(lines: &[Line], rules: &[Rect]) -> Vec<Table> {
    let mut tables: Vec<Table> = Vec::new();
    let mut used = vec![false; rules.len()];
    for first in 0..rules.len() {
        if used[first] {
            continue;
        }
        let begin = rules[first];
        // As far down as there are rules of the same width with a table between them.
        let mut table: Option<Table> = None;
        let mut last = begin;
        for at in first + 1..rules.len() {
            let rule = rules[at];
            let is_same =
                (rule.x0 - begin.x0).abs() < SAME_END && (rule.x1 - begin.x1).abs() < SAME_END;
            if !is_same || rule.y0 - last.y0 < 2.0 {
                continue;
            }
            let between = Rect::new(begin.x0, last.y0, begin.x1, rule.y1);
            let whole = Rect::new(begin.x0, begin.y0, begin.x1, rule.y1);
            if !looks_like_a_table(lines, between)
                && (!looks_like_a_table(lines, whole) || holds_a_full_line(lines, between))
            {
                break;
            }
            used[at] = true;
            last = rule;
            table = Some(Table {
                area: whole,
                rules: Vec::new(),
            });
        }
        if let Some(mut table) = table {
            let inside = |rule: &&Rect| {
                rule.y0 >= table.area.y0 - 1.0
                    && rule.y1 <= table.area.y1 + 1.0
                    && rule.x1 > table.area.x0
                    && rule.x0 < table.area.x1
            };
            table.rules = rules.iter().filter(inside).copied().collect();
            tables.push(table);
        }
    }
    tables.extend(without_rules(lines, &tables));
    tables
}

fn rows<'a>(lines: impl Iterator<Item = &'a Line>) -> Vec<Vec<&'a Line>> {
    let mut rows: Vec<Vec<&Line>> = Vec::new();
    for line in lines {
        match rows.last_mut() {
            Some(row) if (row[0].baseline - line.baseline).abs() < 0.3 * line.size => {
                row.push(line)
            }
            _ => rows.push(vec![line]),
        }
    }
    rows
}

fn is_inside(line: &Line, area: Rect) -> bool {
    let middle = line.area.center();
    middle.y > area.y0 && middle.y < area.y1 && middle.x > area.x0 - 2.0 && middle.x < area.x1 + 2.0
}

/// Whether what stands in the area is mostly several short pieces side by side.
fn looks_like_a_table(lines: &[Line], area: Rect) -> bool {
    let rows = rows(lines.iter().filter(|line| is_inside(line, area)));
    if rows.is_empty() || area.width() < 30.0 {
        return false;
    }
    let with_several = rows.iter().filter(|row| row.len() > 1).count();
    let filled: f64 = rows
        .iter()
        .map(|row| row.iter().map(|line| line.area.width()).sum::<f64>() / area.width())
        .sum();
    with_several * 2 >= rows.len() && filled / (rows.len() as f64) < FULLEST
}

/// Such as the words that tell what the next table shows.
fn holds_a_full_line(lines: &[Line], area: Rect) -> bool {
    lines
        .iter()
        .any(|line| is_inside(line, area) && line.area.width() > 0.85 * area.width())
}

/// At least three rows close to one another, each with three pieces or more.
fn without_rules(lines: &[Line], known: &[Table]) -> Vec<Table> {
    let is_free = |line: &&Line| !known.iter().any(|table| is_inside(line, table.area));
    let mut found = Vec::new();
    let mut current: Vec<Vec<&Line>> = Vec::new();
    let mut finish = |rows: &mut Vec<Vec<&Line>>| {
        if rows.len() >= 3 {
            let areas = rows.iter().flatten().map(|line| line.area);
            if let Some(area) = areas.reduce(|a, b| a.union(b)) {
                found.push(Table {
                    area: area.inflate(1.0, 1.0),
                    rules: Vec::new(),
                });
            }
        }
        rows.clear();
    };
    for row in rows(lines.iter().filter(is_free)) {
        let is_near = current
            .last()
            .is_none_or(|last| row[0].baseline - last[0].baseline < 3.0 * row[0].size);
        if row.len() < 3 || !is_near {
            finish(&mut current);
        }
        if row.len() >= 3 {
            current.push(row);
        }
    }
    finish(&mut current);
    found
}

impl Table {
    pub fn holds(&self, line: &Line) -> bool {
        is_inside(line, self.area)
    }

    /// The lines of each cell. `lines` are those in the table, from top to bottom.
    pub fn cells(&self, lines: Vec<Line>) -> Vec<Vec<Line>> {
        // What stands between the same two rules, above and below.
        let band = |line: &Line| {
            let middle = line.area.center();
            self.rules
                .iter()
                .filter(|rule| rule.y0 < middle.y && rule.x0 <= middle.x && middle.x <= rule.x1)
                .map(|rule| rule.y0)
                .fold(f64::MIN, f64::max)
        };
        let mut bands: Vec<(f64, Vec<Line>)> = Vec::new();
        for line in lines {
            let height = band(&line);
            match bands
                .iter_mut()
                .find(|(other, _)| (other - height).abs() < 0.5)
            {
                Some((_, lines)) => lines.push(line),
                None => bands.push((height, vec![line])),
            }
        }
        bands
            .into_iter()
            .flat_map(|(_, lines)| cells_of_band(lines))
            .collect()
    }
}

/// Between two rules there may be one row, whose cells have several lines, or several rows.
fn cells_of_band(lines: Vec<Line>) -> Vec<Vec<Line>> {
    let row_count = rows(lines.iter()).len();
    let mut columns: Vec<(Rect, Vec<Line>)> = Vec::new();
    for line in lines {
        let same = columns.iter_mut().find(|(area, _)| {
            let shared = area.x1.min(line.area.x1) - area.x0.max(line.area.x0);
            shared > 0.5 * area.width().min(line.area.width())
        });
        match same {
            Some((area, lines)) => {
                *area = area.union(line.area);
                lines.push(line);
            }
            None => columns.push((line.area, vec![line])),
        }
    }
    let is_one_row = row_count > 1
        && columns.len() > 1
        && columns.iter().any(|(_, lines)| lines.len() == 1)
        && row_count <= 6;
    if is_one_row {
        return columns.into_iter().map(|(_, lines)| lines).collect();
    }
    columns
        .into_iter()
        .flat_map(|(_, lines)| lines)
        .map(|line| vec![line])
        .collect()
}

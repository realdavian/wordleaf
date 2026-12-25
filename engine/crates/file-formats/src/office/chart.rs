//! The words of a chart that are no paragraphs: the names of its rows and columns, as the file remembers them
//! from the table behind the chart.

use std::ops::Range;

use roxmltree::Node;

use super::xml::{Vocabulary, inside, name, text_in};

/// The names, each with its place in the source.
pub(crate) fn names<'d>(
    source: &'d str,
    chart: Node<'d, 'd>,
) -> impl Iterator<Item = (Range<usize>, String)> + 'd {
    chart
        .descendants()
        .filter(|node| name(*node) == (Vocabulary::Chart, "v"))
        .filter(|value| {
            value.ancestors().any(|list| {
                matches!(
                    name(list),
                    (
                        Vocabulary::Chart,
                        "strCache" | "strLit" | "multiLvlStrCache" | "tx"
                    )
                )
            })
        })
        .map(|value| (inside(source, value), text_in(value)))
}

//! The places on a page that lead somewhere when they are clicked.

use hayro_interpret::kurbo::{Affine, Rect};
use lopdf::{Dictionary, Document, Object, ObjectId};

/// One link, which has several places when its words run over a line end.
#[derive(Debug, Clone)]
pub(super) struct Link {
    /// Which of the page's annotations it is made of, by their number.
    pub annotations: Vec<usize>,
    pub areas: Vec<Rect>,
}

/// The annotations of a page, each as the file has it.
pub(super) fn annotations(document: &Document, page: ObjectId) -> Vec<Object> {
    document
        .get_dictionary(page)
        .and_then(|page| page.get_deref(b"Annots", document))
        .and_then(Object::as_array)
        .cloned()
        .unwrap_or_default()
}

pub(super) fn dictionary<'a>(document: &'a Document, object: &'a Object) -> Option<&'a Dictionary> {
    document.dereference(object).ok()?.1.as_dict().ok()
}

/// `to_page` leads from the file's own coordinates to those of the page as it is seen.
pub(super) fn links(document: &Document, page: ObjectId, to_page: Affine) -> Vec<Link> {
    let mut links: Vec<Link> = Vec::new();
    let mut last_target: Option<[Option<Object>; 2]> = None;
    for (number, annotation) in annotations(document, page).iter().enumerate() {
        let Some(annotation) = dictionary(document, annotation) else {
            continue;
        };
        let is_link = annotation
            .get_deref(b"Subtype", document)
            .and_then(Object::as_name)
            .is_ok_and(|kind| kind == b"Link");
        let area = area_of(document, annotation).filter(|_| is_link);
        let Some(area) = area else {
            continue;
        };
        let area = to_page.transform_rect_bbox(area);
        let part = |key: &[u8]| annotation.get(key).ok().cloned();
        let target = [part(b"A"), part(b"Dest")];
        let goes_on = last_target.as_ref() == Some(&target)
            && links.last().is_some_and(|link| {
                link.areas.last().is_some_and(|last| {
                    area.y0 > last.y0 + 0.5 * last.height() && area.y0 < last.y1 + last.height()
                })
            });
        match links.last_mut() {
            Some(link) if goes_on => {
                link.annotations.push(number);
                link.areas.push(area);
            }
            _ => links.push(Link {
                annotations: vec![number],
                areas: vec![area],
            }),
        }
        last_target = Some(target);
    }
    links
}

fn area_of(document: &Document, annotation: &Dictionary) -> Option<Rect> {
    let sides = annotation
        .get_deref(b"Rect", document)
        .ok()?
        .as_array()
        .ok()?;
    let sides: Vec<f64> = sides
        .iter()
        .filter_map(|side| document.dereference(side).ok()?.1.as_float().ok())
        .map(f64::from)
        .collect();
    let [x0, y0, x1, y1] = sides[..] else {
        return None;
    };
    Some(Rect::new(x0, y0, x1, y1).abs())
}

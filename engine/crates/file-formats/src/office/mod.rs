//! What Word and PowerPoint files have in common: a package of XML parts, and paragraphs made of runs of text
//! that look alike. A part is never written anew: the words are exchanged in its own XML, and every other
//! byte stays as it was.

pub(crate) mod chart;
pub(crate) mod drawing_text;
pub(crate) mod exchange;
pub(crate) mod language;
pub(crate) mod package;
pub(crate) mod paragraph;
pub(crate) mod texts;
pub(crate) mod xml;

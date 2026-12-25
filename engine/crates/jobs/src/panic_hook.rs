//! The app's panic hook. A panic's message may hold text of the document, so only its place is told.

use std::io::Write;
use std::panic::Location;

/// Sets the process's panic hook to one that says where a panic happened and never what it said. For the app
/// to call once, as it starts.
pub fn hide_panic_messages() {
    std::panic::set_hook(Box::new(|panic| {
        let line = panic_line(panic.location());
        tracing::error!("{line}");
        // Not `eprintln!`, which panics on a closed stream: a hook that panics ends the process.
        let _ = writeln!(std::io::stderr(), "{line}");
    }));
}

fn panic_line(place: Option<&Location<'_>>) -> String {
    match place {
        Some(place) => format!("panic at {place}"),
        None => "panic at an unknown place".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_told_by_its_file_line_and_column() {
        let place = Location::caller();

        let line = panic_line(Some(place));

        let expected = format!("panic at {}:{}:{}", file!(), place.line(), place.column());
        assert_eq!(line, expected);
        assert_eq!(panic_line(None), "panic at an unknown place");
    }
}

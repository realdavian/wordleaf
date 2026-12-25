//! Trouble that a step did not sort, recognised all the same.

use std::error::Error;
use std::io;

use flows::StopCause;
use storage::StorageError;
use tokio::time::error::Elapsed;

/// Trouble that concerns the whole job: otherwise every unit would meet it in turn and be skipped.
pub(crate) fn whole_job_trouble(error: &(dyn Error + 'static)) -> Option<StopCause> {
    causes(error).find_map(|cause| {
        if matches!(cause.downcast_ref(), Some(StorageError::DiskFull)) {
            return Some(StopCause::DiskFull);
        }
        use io::ErrorKind as Kind;
        match cause.downcast_ref::<io::Error>()?.kind() {
            Kind::StorageFull | Kind::QuotaExceeded => Some(StopCause::DiskFull),
            // Not a time-out, which one heavy request can cause, nor a connection broken off, which
            // one request that brings down a helper process can.
            Kind::ConnectionRefused
            | Kind::NotConnected
            | Kind::NetworkUnreachable
            | Kind::HostUnreachable
            | Kind::NetworkDown => Some(StopCause::NoConnection),
            _ => None,
        }
    })
}

pub(crate) fn is_time_out(error: &(dyn Error + 'static)) -> bool {
    causes(error).any(|cause| {
        cause.is::<Elapsed>()
            || cause
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::TimedOut)
    })
}

/// A connection that was there and broke off. It may be back at the next try.
pub(crate) fn is_broken_connection(error: &(dyn Error + 'static)) -> bool {
    use io::ErrorKind as Kind;
    causes(error).any(|cause| {
        cause.downcast_ref::<io::Error>().is_some_and(|error| {
            matches!(
                error.kind(),
                Kind::ConnectionReset | Kind::ConnectionAborted | Kind::BrokenPipe
            )
        })
    })
}

/// The error, what caused it, what caused that, and so on.
fn causes<'a>(error: &'a (dyn Error + 'static)) -> impl Iterator<Item = &'a (dyn Error + 'static)> {
    std::iter::successors(Some(error), |&error| {
        match error.downcast_ref::<io::Error>() {
            // An `io::Error` made from another error gives that one's cause as its own, and so would hide it.
            Some(wrapper) => wrapper
                .get_ref()
                .map(|inner| inner as &(dyn Error + 'static)),
            None => error.source(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("wrapped")]
    struct Wrapped(#[source] io::Error);

    fn error(kind: io::ErrorKind) -> io::Error {
        io::Error::from(kind)
    }

    #[test]
    fn trouble_is_found_however_deep_it_is_wrapped() {
        let full = io::ErrorKind::StorageFull;
        for wrapped in [
            Box::new(error(full)) as Box<dyn Error>,
            Box::new(Wrapped(error(full))),
            Box::new(io::Error::other(error(full))),
            Box::new(io::Error::other(Wrapped(io::Error::other(error(full))))),
            Box::new(Wrapped(io::Error::other(StorageError::DiskFull))),
        ] {
            assert_eq!(
                whole_job_trouble(wrapped.as_ref()),
                Some(StopCause::DiskFull),
                "{wrapped:?}"
            );
        }
    }

    #[test]
    fn a_connection_broken_off_is_not_taken_for_a_lost_one() {
        use io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset};
        for kind in [ConnectionReset, ConnectionAborted, BrokenPipe] {
            let broken = Wrapped(error(kind));

            assert_eq!(whole_job_trouble(&broken), None, "{kind:?}");
            assert!(is_broken_connection(&broken), "{kind:?}");
        }
        let refused = error(io::ErrorKind::ConnectionRefused);
        assert_eq!(whole_job_trouble(&refused), Some(StopCause::NoConnection));
        assert!(!is_broken_connection(&refused));
    }

    #[test]
    fn a_time_out_and_an_ordinary_error_concern_one_unit_only() {
        let timed_out = Wrapped(error(io::ErrorKind::TimedOut));
        assert_eq!(whole_job_trouble(&timed_out), None);
        assert!(is_time_out(&timed_out));

        let ordinary = Wrapped(error(io::ErrorKind::InvalidData));
        assert_eq!(whole_job_trouble(&ordinary), None);
        assert!(!is_time_out(&ordinary));
    }
}

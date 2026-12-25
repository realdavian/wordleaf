//! Runs jobs. A job runs its flow from the first unit that is not saved, so stopping it at any moment, for
//! any reason, loses only what was in flight.

#[cfg(panic = "abort")]
compile_error!(
    "a panic in a step has to unwind, so that it counts against its unit: remove panic = \"abort\""
);

mod blame;
mod catch_panic;
mod events;
mod fingerprint;
mod finished_work;
mod pace;
mod panic_hook;
mod policy;
mod prepared_step;
mod recorder;
mod request_end;
mod runner;
mod service_check;
mod step_run;
mod trouble;
mod work_queue;

pub use events::{JobEvent, why_stopped};
pub use finished_work::{FinishedWork, MadeWith};
pub use panic_hook::hide_panic_messages;
pub use policy::RetryPolicy;
pub use runner::{JobRunner, JobRunnerError, RunOptions};

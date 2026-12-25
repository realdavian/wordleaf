//! Made-up worlds: thousands of small jobs, each with its own bad units, outages, pauses and kills, from a
//! fixed seed and on the paused clock. A user resumes each job until it is done, and in time puts right what
//! only a user can. Four rules hold in every world:
//!
//! - never stuck: a job reaches its end, unless every unit is bad or an outage never ends, and each stop
//!   says why;
//! - never wrongly blamed: a healthy unit keeps its original only after it met four separate outages in a
//!   request of its own, two where it was refused or told to wait, and these are counted;
//! - nothing lost or done twice: a finished unit stays finished; it is asked for again only by itself, and
//!   what that makes is thrown away;
//! - bounded: a unit is sent at most `SENDS` times and twice more for every run that stopped, not counting the
//!   times it was told to wait or tried with smaller settings, which have limits of their own. This begins anew when the job has failed as nothing could be done, since resuming
//!   it then tries everything again.
//!
//! `WORLD=<number>` plays that one world and prints what happened in it. `FIRST_WORLD=<number>` plays as many
//! as ever from there on.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use flows::{
    Flow, FlowStep, IStep, JobIsStopping, StepCatalog, StepError, StepFailure, StepFuture,
    StepInfo, StepInput, StepResults, StepType, StopCause, Unit,
};
use jobs::{JobEvent, JobRunner, RunOptions};
use storage::{JobId, JobState, JobStorage, StoredResult, UnitState};
use tokio::time::{Instant, sleep, sleep_until, timeout};

const WORLDS: u64 = 3000;
/// How long the step waits for an answer before it gives a request up.
const REQUEST_LIMIT: Duration = Duration::from_secs(20);
const SENDS: u32 = 40;
/// How often the user resumes a job before giving it up, once no outage is left that ends by itself, and how much
/// more often for each unit that brings the
/// service down: such a unit may stop the job four times by itself, and a few times beside others.
const RUNS: u32 = 80;
const RUNS_PER_KILLER: u32 = 10;
const PANIC: &str = "a made-up bad unit";

/// Whether one world is played by itself, to see what happens in it.
fn is_played_alone() -> bool {
    std::env::var_os("WORLD").is_some()
}

/// SplitMix64: the same numbers on every computer, without another crate.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit.max(1)
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }

    /// A length of time up to `most`, short ones as likely as long ones by their order of size.
    fn length(&mut self, most: Duration) -> Duration {
        let doublings = 64 - (most.as_millis() as u64 / 10).leading_zeros();
        let longest = 10 << self.below(u64::from(doublings));
        Duration::from_millis(longest + self.below(longest))
    }
}

/// What is wrong with a unit, for good.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Bad {
    Refused,
    UnusableAnswer,
    RunsOn,
    /// The step starts its helper again, which takes a while.
    KillsTheHelper,
    /// Only the user can start the server again.
    KillsTheServer,
    TooLarge,
    Panics,
    AlwaysToldToWait,
    GatewayTimeout,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Trouble {
    Loading,
    TooManyRequests,
    Frozen,
    NotListening,
    ServerError,
    /// The service refuses everything, in words the step does not know: the credit is gone.
    RefusesAll,
    /// The same, said so that the step knows.
    NoCredit,
    /// Only real requests take too long: the small one goes through.
    TooSlow,
    /// Only real requests find no room.
    NoRoom,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ends {
    ByItself,
    ByTheUser,
    Never,
}

#[derive(Debug, Clone, Copy)]
struct Outage {
    trouble: Trouble,
    from: Instant,
    until: Instant,
    ends: Ends,
}

#[derive(Debug, Clone, Copy)]
enum Interruption {
    Pause,
    Kill,
}

#[derive(Debug)]
struct World {
    /// What is wrong with each unit, for those that are bad.
    bad: Vec<Option<Bad>>,
    /// Healthy units, but a request in which one of them has company fails.
    fails_in_company: Vec<bool>,
    sizes: Vec<u32>,
    time_per_unit: Duration,
    requests_at_once: usize,
    units_per_request: usize,
    /// Whether a unit that is refused or unusable is told on its own, or fails its whole request.
    tells_each_unit: bool,
    /// How long a helper that died takes to come back, and what is heard of it meanwhile.
    helper_takes: Duration,
    helper_says: Trouble,
    /// What is heard of a server that is down.
    server_says: Trouble,
    /// The waiting time named with "too many requests".
    named_wait: Duration,
    /// One for each of the first runs, after this long.
    interruptions: Vec<(Interruption, Duration)>,
}

#[derive(Default)]
struct Happened {
    outages: Vec<Outage>,
    helper_is_dead: bool,
    helper_back_at: Option<Instant>,
    helper_deaths: u32,
    server_is_down: bool,
    server_deaths: u32,
    /// What each finished unit was first made as.
    finished: HashMap<String, String>,
    asked_again_in_company: Vec<String>,
    /// The sends of finished units, by unit and number.
    asked_again: Vec<(String, u32)>,
    sends: HashMap<String, u32>,
    /// Which of its `sends` do not count, by their number.
    not_counted: HashMap<String, HashSet<u32>>,
    /// How often the load of the job as a whole was reduced.
    job_reductions: u32,
    /// The outages each unit met in a request of its own.
    met: HashMap<String, HashSet<u32>>,
    /// Units that an outage refused or told to wait.
    heard_no: HashSet<String>,
    /// A unit was sent so often that the world is given up, so that a runner that never stops ends too.
    ran_away: Option<String>,
}

fn make(random: &mut Random) -> (World, Vec<Outage>) {
    let units = match random.below(100) {
        0..70 => 1 + random.below(12),
        70..94 => 13 + random.below(38),
        _ => 51 + random.below(150),
    } as usize;
    let requests_at_once = random.pick(&[1, 1, 1, 2, 4, 16, 64]);
    let units_per_request = random.pick(&[1, 1, 1, 2, 4, 8]);
    let time_per_unit = Duration::from_millis(random.pick(&[10, 100, 500, 2000]));

    let how_bad = random.below(100);
    let tail = units - random.below(units as u64 / 3 + 1) as usize;
    let few: Vec<u64> = (0..1 + random.below(3))
        .map(|_| random.below(units as u64))
        .collect();
    let bad: Vec<Option<Bad>> = (0..units)
        .map(|unit| {
            let is_bad = match how_bad {
                0..45 => false,
                45..80 => few.contains(&(unit as u64)),
                80..92 => random.below(4) == 0,
                92..97 => unit >= tail,
                _ => true,
            };
            let kinds = [
                Bad::Refused,
                Bad::UnusableAnswer,
                Bad::RunsOn,
                Bad::KillsTheHelper,
                Bad::KillsTheServer,
                Bad::TooLarge,
                Bad::Panics,
                Bad::AlwaysToldToWait,
                Bad::GatewayTimeout,
            ];
            is_bad.then(|| random.pick(&kinds))
        })
        .collect();
    let in_company = units_per_request > 1 && random.below(4) == 0;
    let fails_in_company = bad
        .iter()
        .map(|bad| in_company && bad.is_none() && random.below(5) == 0)
        .collect();
    let sizes = (0..units).map(|_| 1 + random.below(100) as u32).collect();

    // About how long the work takes, so that outages and interruptions fall inside it.
    let rounds = (units as u32).div_ceil((requests_at_once * units_per_request) as u32);
    let work = time_per_unit * (rounds * units_per_request as u32 + 1);
    let now = Instant::now();
    let how_many = random.pick(&[0, 0, 0, 1, 1, 1, 2, 3, 6]);
    let outages = (0..how_many)
        .map(|_| {
            let trouble = random.pick(&[
                Trouble::Loading,
                Trouble::TooManyRequests,
                Trouble::Frozen,
                Trouble::NotListening,
                Trouble::ServerError,
                Trouble::RefusesAll,
                Trouble::NoCredit,
                Trouble::TooSlow,
                Trouble::TooSlow,
                Trouble::NoRoom,
                Trouble::NoRoom,
            ]);
            let from = now + Duration::from_millis(random.below(work.as_millis() as u64));
            let ends = match trouble {
                Trouble::RefusesAll | Trouble::NoCredit => Ends::ByTheUser,
                Trouble::TooSlow | Trouble::NoRoom => random.pick(&[
                    Ends::ByItself,
                    Ends::ByItself,
                    Ends::ByItself,
                    Ends::ByTheUser,
                    Ends::Never,
                ]),
                _ => Ends::ByItself,
            };
            // Long enough, at the most, for every unit to fail several times.
            let longest = match trouble {
                Trouble::TooSlow | Trouble::NoRoom => Duration::from_secs(100 * units as u64),
                _ => Duration::from_secs(3600),
            };
            let until = match ends {
                Ends::ByItself => from + random.length(longest),
                Ends::ByTheUser | Ends::Never => from + Duration::from_secs(1 << 40),
            };
            Outage {
                trouble,
                from,
                until,
                ends,
            }
        })
        .collect();
    // At most two kills: a unit that is alone in flight at three of them is skipped, as meant.
    let mut interruptions = Vec::new();
    for (what, how_many) in [
        (Interruption::Pause, random.pick(&[0, 0, 0, 1, 2, 3])),
        (Interruption::Kill, random.pick(&[0, 0, 0, 1, 2])),
    ] {
        for _ in 0..how_many {
            let after = Duration::from_millis(random.below(work.as_millis() as u64));
            interruptions.push((what, after));
        }
    }
    let world = World {
        bad,
        fails_in_company,
        sizes,
        time_per_unit,
        requests_at_once,
        units_per_request,
        tells_each_unit: random.below(2) == 0,
        helper_takes: Duration::from_millis(random.below(120_000)),
        helper_says: random.pick(&[Trouble::Loading, Trouble::Frozen, Trouble::NotListening]),
        server_says: random.pick(&[Trouble::NotListening, Trouble::ServerError]),
        named_wait: Duration::from_secs(random.pick(&[0, 0, 5, 60])),
        interruptions,
    };
    (world, outages)
}

fn unclear(reason: &str) -> StepFailure {
    StepFailure::NoClearAnswer {
        reason: reason.into(),
    }
}

fn told_to_wait(wait: Duration, reason: &str) -> StepFailure {
    StepFailure::WaitAndRetry {
        wait,
        reason: reason.into(),
    }
}

/// The one step of a world's job.
#[derive(Clone)]
struct MadeUp {
    start: Instant,
    world: Arc<World>,
    happened: Arc<Mutex<Happened>>,
}

impl MadeUp {
    fn happened(&self) -> MutexGuard<'_, Happened> {
        self.happened.lock().unwrap()
    }

    fn number(unit: &str) -> usize {
        unit.parse().unwrap()
    }

    /// What stands in the way of a request now, with a number that tells one outage from another, and when it
    /// is over if that is known.
    fn in_the_way(&self, is_real: bool) -> Option<(u32, Trouble, Option<Instant>)> {
        let now = Instant::now();
        let mut happened = self.happened();
        if happened.server_is_down {
            let id = 2000 + happened.server_deaths;
            return Some((id, self.world.server_says, None));
        }
        // Whoever asks first after the helper died starts it again.
        if std::mem::take(&mut happened.helper_is_dead) {
            happened.helper_back_at = Some(now + self.world.helper_takes);
        }
        if let Some(back) = happened.helper_back_at.filter(|back| *back > now) {
            let id = 1000 + happened.helper_deaths;
            return Some((id, self.world.helper_says, Some(back)));
        }
        happened
            .outages
            .iter()
            .enumerate()
            .find(|(_, outage)| {
                let meets =
                    is_real || !matches!(outage.trouble, Trouble::TooSlow | Trouble::NoRoom);
                meets && outage.from <= now && now < outage.until
            })
            .map(|(id, outage)| (id as u32, outage.trouble, Some(outage.until)))
    }

    /// Notes what the units of one request met, if it was a request of one.
    fn met(&self, units: &[String], outage: u32, is_a_no: bool) {
        if let [unit] = units {
            let mut happened = self.happened();
            happened.met.entry(unit.clone()).or_default().insert(outage);
            if is_a_no {
                happened.heard_no.insert(unit.clone());
            }
        }
    }

    fn do_not_count(&self, units: &[String]) {
        let mut happened = self.happened();
        for unit in units {
            let number = happened.sends[unit];
            let not_counted = happened.not_counted.entry(unit.clone()).or_default();
            not_counted.insert(number);
        }
    }

    /// Meets whatever stands in the way. The small request has no units.
    async fn reach_the_service(&self, units: &[String], is_real: bool) -> Result<(), StepError> {
        while let Some((id, trouble, until)) = self.in_the_way(is_real) {
            let is_a_no = matches!(
                trouble,
                Trouble::Loading | Trouble::TooManyRequests | Trouble::RefusesAll
            );
            self.met(units, id, is_a_no);
            let failure = match trouble {
                Trouble::Loading => told_to_wait(Duration::ZERO, "503, the model is loading."),
                Trouble::TooManyRequests => told_to_wait(self.world.named_wait, "429."),
                Trouble::ServerError => unclear("500"),
                Trouble::RefusesAll => StepFailure::SkipUnit {
                    reason: "400, your credit balance is too low.".into(),
                },
                Trouble::NoCredit => StepFailure::StopJob {
                    cause: StopCause::NoCredit,
                    why: "There is no credit left.".into(),
                },
                Trouble::NoRoom => StepFailure::ReduceLoad {
                    reason: "There is not enough memory.".into(),
                },
                Trouble::TooSlow => {
                    sleep(REQUEST_LIMIT).await;
                    return Err(unclear("The request took too long.").into());
                }
                Trouble::NotListening => {
                    sleep(Duration::from_millis(1)).await;
                    return Err(io::Error::from(io::ErrorKind::ConnectionRefused).into());
                }
                Trouble::Frozen => {
                    // A server that comes back in time answers as if nothing had been.
                    if let Some(until) = until
                        && until - Instant::now() <= REQUEST_LIMIT
                    {
                        sleep_until(until).await;
                        continue;
                    }
                    sleep(REQUEST_LIMIT).await;
                    return Err(unclear("The request took too long.").into());
                }
            };
            sleep(Duration::from_millis(10)).await;
            if matches!(failure, StepFailure::WaitAndRetry { .. }) {
                self.do_not_count(units);
            }
            return Err(failure.into());
        }
        Ok(())
    }

    fn tell(
        &self,
        unit: &str,
        failure: StepFailure,
        results: &StepResults,
    ) -> Result<(), StepError> {
        if self.world.tells_each_unit {
            results.fail(unit, failure)
        } else {
            Err(failure.into())
        }
    }

    fn deaths(&self) -> (u32, u32) {
        let happened = self.happened();
        (happened.helper_deaths, happened.server_deaths)
    }

    async fn work(
        &self,
        units: &[String],
        reductions: u32,
        results: &StepResults,
    ) -> Result<(), StepError> {
        if is_played_alone() {
            println!("  sent at {:?}: {}", self.start.elapsed(), units.join(" "));
        }
        {
            let mut happened = self.happened();
            for unit in units {
                let not_counted = happened.not_counted.get(unit).map_or(0, HashSet::len) as u32;
                let sends = happened.sends.entry(unit.clone()).or_default();
                *sends += 1;
                let sends = *sends;
                if sends - not_counted > SENDS + 2 * RUNS {
                    let how = format!(
                        "unit {unit} was sent {sends} times, {not_counted} of them not counted"
                    );
                    happened.ran_away = Some(how);
                }
                if happened.finished.contains_key(unit) {
                    happened.asked_again.push((unit.clone(), sends));
                    if units.len() > 1 {
                        happened.asked_again_in_company.push(unit.clone());
                    }
                }
            }
        }
        if reductions > self.happened().job_reductions {
            self.do_not_count(units);
        }
        if self.happened().ran_away.is_some() {
            return Err(StepFailure::StopJob {
                cause: StopCause::NeedsAttention,
                why: "The world is given up.".into(),
            }
            .into());
        }
        let bad = |unit: &String| self.world.bad[Self::number(unit)];
        if units.iter().any(|unit| bad(unit) == Some(Bad::TooLarge)) {
            return Err(StepFailure::ReduceLoad {
                reason: "There is not enough memory.".into(),
            }
            .into());
        }
        if units.len() > 1
            && units
                .iter()
                .any(|unit| self.world.fails_in_company[Self::number(unit)])
        {
            return Err(unclear("The answers could not be told apart.").into());
        }
        for unit in units {
            let deaths = self.deaths();
            self.reach_the_service(units, true).await?;
            sleep(self.world.time_per_unit).await;
            match bad(unit) {
                Some(Bad::KillsTheHelper) => {
                    let mut happened = self.happened();
                    happened.helper_is_dead = true;
                    happened.helper_deaths += 1;
                }
                Some(Bad::KillsTheServer) => {
                    let mut happened = self.happened();
                    happened.server_is_down = true;
                    happened.server_deaths += 1;
                }
                Some(Bad::RunsOn) => {
                    sleep(REQUEST_LIMIT).await;
                    return Err(unclear("The request took too long.").into());
                }
                _ => {}
            }
            // Whoever's unit brought it down, every request in flight loses its connection.
            let now = self.deaths();
            if now != deaths {
                let id = if now.0 != deaths.0 {
                    1000 + now.0
                } else {
                    2000 + now.1
                };
                self.met(units, id, false);
                return Err(unclear("The connection was closed.").into());
            }
            self.reach_the_service(units, true).await?;
            match bad(unit) {
                Some(Bad::Panics) => panic!("{PANIC}"),
                Some(Bad::Refused) => {
                    let refused = StepFailure::SkipUnit {
                        reason: "400, the text is refused.".into(),
                    };
                    self.tell(unit, refused, results)?;
                }
                Some(Bad::UnusableAnswer) => {
                    let unusable = StepFailure::UnusableAnswer {
                        reason: "A number is missing from the answer.".into(),
                    };
                    self.tell(unit, unusable, results)?;
                }
                Some(Bad::AlwaysToldToWait) => {
                    self.do_not_count(std::slice::from_ref(unit));
                    self.tell(unit, told_to_wait(Duration::ZERO, "503."), results)?;
                }
                Some(Bad::GatewayTimeout) => self.tell(unit, unclear("504"), results)?,
                _ => {
                    // Each time something else, so that what is thrown away can be told from what is kept.
                    let made = format!("{unit} at {}", self.happened().sends[unit]);
                    let handed = results.finish(unit, &made);
                    let is_saved = handed
                        .as_ref()
                        .map_or_else(|e| e.downcast_ref::<JobIsStopping>().is_some(), |()| true);
                    if is_saved {
                        self.happened().finished.entry(unit.clone()).or_insert(made);
                    }
                    handed?;
                }
            }
        }
        Ok(())
    }
}

impl IStep for MadeUp {
    fn info(&self) -> StepInfo {
        StepInfo {
            version: "1".into(),
            requests_at_once: self.world.requests_at_once,
            units_per_request: self.world.units_per_request,
            ..StepInfo::default()
        }
    }

    fn units<'a>(&'a self, _: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        let units = self
            .world
            .sizes
            .iter()
            .enumerate()
            .map(|(number, size)| Unit::new(number.to_string()).size(*size));
        Box::pin(async move { Ok(units.collect()) })
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(self.work(units, input.load_reductions, results))
    }

    /// The small request meets what meets any other, and takes a moment.
    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        Some(Box::pin(async {
            self.reach_the_service(&[], false).await?;
            sleep(Duration::from_millis(50)).await;
            self.reach_the_service(&[], false).await
        }))
    }
}

/// Which of the rules a world broke, and how.
#[derive(Debug, Default)]
struct Broken {
    stuck: Option<String>,
    wrongly_blamed: Option<String>,
    lost_or_done_twice: Option<String>,
    unbounded: Option<String>,
    /// Healthy units that kept their original after as many outages as that takes.
    unlucky: usize,
}

struct Played {
    storage: Arc<JobStorage>,
    job: JobId,
    /// The world's own name for its step, so that worlds can share a job: making one waits for the disk
    /// several times over.
    step_id: String,
    step: MadeUp,
    runner: JobRunner,
    events: Arc<Mutex<Vec<JobEvent>>>,
}

impl Played {
    fn new(seed: u64, random: &mut Random, storage: Arc<JobStorage>, job: JobId) -> Self {
        let (world, outages) = make(random);
        let step = MadeUp {
            start: Instant::now(),
            world: Arc::new(world),
            happened: Arc::new(Mutex::new(Happened {
                outages,
                ..Happened::default()
            })),
        };
        let made = step.clone();
        let kind = StepType::new("work", "Work", "A made-up step.", move |_| {
            Ok(Box::new(made.clone()) as Box<dyn IStep>)
        });
        let step_id = format!("world {seed}");
        let flow = Flow::straight("world", [FlowStep::new(&step_id, "work")]);
        storage.set_flow(&job, &flow.encode().unwrap()).unwrap();
        let runner = JobRunner::new(storage.clone(), StepCatalog::new([kind]).unwrap());
        if is_played_alone() {
            println!("world {seed}: {:#?}", step.world);
            println!("outages: {:#?}", step.happened().outages);
        }
        Self {
            storage,
            job,
            step_id,
            step,
            runner,
            events: Arc::default(),
        }
    }

    /// Runs the job once, interrupted or not.
    async fn run(&self, interruption: Option<(Interruption, Duration)>) -> JobState {
        let (events, step) = (self.events.clone(), self.step.clone());
        let run = self
            .runner
            .run(&self.job, RunOptions::default(), move |event| {
                if let JobEvent::ReducedLoad { reductions, .. } = event {
                    step.happened().job_reductions = reductions;
                }
                events.lock().unwrap().push(event);
            });
        match interruption {
            None => run.await.unwrap(),
            Some((Interruption::Pause, after)) => {
                tokio::pin!(run);
                // In this order, so that a world plays the same way every time.
                tokio::select! {
                    biased;
                    state = &mut run => state.unwrap(),
                    () = sleep(after) => {
                        self.runner.pause(&self.job).unwrap();
                        run.await.unwrap()
                    }
                }
            }
            Some((Interruption::Kill, after)) => match timeout(after, run).await {
                Ok(state) => state.unwrap(),
                // What the next start does after the process has died.
                Err(_) => {
                    self.storage
                        .set_state(&self.job, JobState::Running, None, None)
                        .unwrap();
                    self.storage.recover_unfinished_work().unwrap();
                    self.storage.job(&self.job).unwrap().unwrap().state
                }
            },
        }
    }

    fn check(&self, runs: u32, broken: &mut Broken) {
        let world = &self.step.world;
        let happened = self.step.happened();
        let mut saved = HashSet::new();
        broken.unlucky = 0;
        for event in self.events.lock().unwrap().iter() {
            match event {
                JobEvent::UnitSkipped { unit, reason, .. }
                    if world.bad[MadeUp::number(unit)].is_none() =>
                {
                    let outages = happened.met.get(unit).map_or(0, HashSet::len);
                    if outages >= 4 || (outages >= 2 && happened.heard_no.contains(unit)) {
                        broken.unlucky += 1;
                    } else {
                        broken.wrongly_blamed.get_or_insert_with(|| {
                            format!("unit {unit} was skipped after {outages} outages: {reason}")
                        });
                    }
                }
                JobEvent::UnitSaved { unit, .. } if !saved.insert(unit.clone()) => {
                    broken
                        .lost_or_done_twice
                        .get_or_insert_with(|| format!("unit {unit} was saved twice"));
                }
                _ => {}
            }
        }
        if let Some(unit) = happened.asked_again_in_company.first() {
            broken
                .lost_or_done_twice
                .get_or_insert_with(|| format!("finished unit {unit} was asked for again"));
        }
        let units = world.sizes.len() as u32;
        let is_counted = |(unit, number): &&(String, u32)| {
            let not_counted = happened.not_counted.get(unit);
            not_counted.is_none_or(|numbers| !numbers.contains(number))
        };
        let asked_again = happened.asked_again.iter().filter(is_counted).count() as u32;
        if asked_again > 2 * runs + 5 * units {
            broken.unbounded.get_or_insert_with(|| {
                format!("finished units were asked {asked_again} times again")
            });
        }
        for (unit, sends) in &happened.sends {
            let not_counted = happened.not_counted.get(unit).map_or(0, HashSet::len) as u32;
            if sends - not_counted > SENDS + 2 * runs {
                broken.unbounded.get_or_insert_with(|| {
                    format!("unit {unit} was sent {sends} times, {not_counted} of them not counted")
                });
            }
        }
        let Some(list) = self.storage.unit_list(&self.step_id, &self.job).unwrap() else {
            return;
        };
        let records = self.storage.units(&list).unwrap();
        let done: HashSet<&String> = records
            .iter()
            .filter(|unit| unit.state == UnitState::Done)
            .map(|unit| &unit.key)
            .collect();
        for (unit, made) in &happened.finished {
            let kept = self.storage.stored(unit, &list).unwrap();
            let as_made = StoredResult::Result(made.clone().into_bytes());
            if !done.contains(unit) || kept != Some(as_made) {
                broken
                    .lost_or_done_twice
                    .get_or_insert_with(|| format!("finished unit {unit} is not as it was made"));
            }
        }
    }

    /// Runs the job as a user would, resuming it whenever it has stopped.
    async fn play(self, random: &mut Random) -> Broken {
        let mut broken = Broken::default();
        let mut interruptions = self.step.world.interruptions.clone();
        interruptions.reverse();
        let verbose = is_played_alone();
        let start = Instant::now();
        let all_are_bad = self.step.world.bad.iter().all(Option::is_some);
        let never_ends = self
            .step
            .happened()
            .outages
            .iter()
            .any(|outage| outage.ends == Ends::Never);
        let kills = [Some(Bad::KillsTheServer), Some(Bad::KillsTheHelper)];
        let bad = self.step.world.bad.iter();
        let killers = bad.filter(|bad| kills.contains(bad)).count();
        let most_runs = RUNS + RUNS_PER_KILLER * killers as u32;
        let mut runs_since_start = 0;
        let mut runs_since_outages = 0;
        for runs in 1.. {
            let month = Duration::from_secs(30 * 24 * 3600);
            let Ok(state) = timeout(month, self.run(interruptions.pop())).await else {
                broken.stuck = Some("a run did not end in a month".into());
                break;
            };
            runs_since_start += 1;
            self.check(runs_since_start, &mut broken);
            if let Some(how) = self.step.happened().ran_away.clone() {
                broken.unbounded = Some(how);
                break;
            }
            let why = self.storage.job(&self.job).unwrap().unwrap();
            if verbose {
                println!(
                    "run {runs}, at {:?}: {state:?} {:?} {:?}",
                    start.elapsed(),
                    why.stop_cause,
                    why.reason
                );
            }
            if state == JobState::Done {
                break;
            }
            // A job that was killed is its own reason.
            if why.reason.as_deref().unwrap_or_default().is_empty()
                && state != JobState::Interrupted
            {
                broken.stuck = Some(format!("it stopped as {state:?} and did not say why"));
                break;
            }
            // Nothing can be done for such a job: it is enough that it has stopped and said why.
            if (all_are_bad && (state == JobState::Failed || runs >= 10))
                || (never_ends && runs >= 10)
            {
                break;
            }
            let now = Instant::now();
            let lasts = |outage: &Outage| outage.ends == Ends::ByItself && now < outage.until;
            if !self.step.happened().outages.iter().any(lasts) {
                runs_since_outages += 1;
            }
            if runs_since_outages == most_runs {
                let cause = why.stop_cause.unwrap_or_default();
                let reason = why.reason.unwrap_or_default();
                broken.stuck = Some(format!("still {state:?} ({cause}: {reason})"));
                break;
            }
            if state == JobState::Failed {
                let mut happened = self.step.happened();
                happened.sends.clear();
                happened.not_counted.clear();
                runs_since_start = 0;
            }
            // The user comes back after a while, and sooner or later puts right what only a user can.
            sleep(random.length(Duration::from_secs(1800))).await;
            if runs > 3 || random.below(2) == 0 {
                let now = Instant::now();
                let mut happened = self.step.happened();
                happened.server_is_down = false;
                for outage in &mut happened.outages {
                    if outage.ends == Ends::ByTheUser && outage.from <= now {
                        outage.until = now;
                    }
                }
            }
        }
        if verbose {
            for event in self.events.lock().unwrap().iter() {
                println!("{event:?}");
            }
        }
        broken
    }
}

/// The made-up panics are many and say nothing; anything else is printed as ever.
fn hide_the_made_up_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let payload = panic.payload();
        let said = payload.downcast_ref::<String>().map(String::as_str);
        if said.or_else(|| payload.downcast_ref::<&str>().copied()) != Some(PANIC) {
            usual(panic);
        }
    }));
}

#[tokio::test(start_paused = true)]
async fn every_made_up_world_keeps_the_rules() {
    hide_the_made_up_panics();
    let only: Option<u64> = std::env::var("WORLD").ok().map(|n| n.parse().unwrap());
    let first: u64 = std::env::var("FIRST_WORLD").map_or(0, |n| n.parse().unwrap());
    let seeds = only.map_or(first..first + WORLDS, |seed| seed..seed + 1);
    let mut found: BTreeMap<&str, Vec<(u64, String)>> = BTreeMap::new();
    let mut unlucky = 0;
    let mut shared = None;
    for seed in seeds {
        if shared.is_none() || seed % 200 == 0 {
            let folder = tempfile::tempdir().unwrap();
            let storage = JobStorage::open(&folder.path().join("data")).unwrap();
            // Thousands of worlds would else spend minutes waiting for the disk.
            storage.stop_waiting_for_the_disk().unwrap();
            let storage = Arc::new(storage);
            let source = folder.path().join("source.txt");
            std::fs::write(&source, "source").unwrap();
            let flow = Flow::straight("world", []).encode().unwrap();
            let job = storage.create_job(&flow, &source, "en", "zh").unwrap();
            shared = Some((folder, storage, job));
        }
        let (_, storage, job) = shared.as_ref().unwrap();
        // Each world has numbers of its own, so that one of them can be played by itself.
        let mut random = Random(seed.wrapping_mul(0x2545_f491_4f6c_dd1d));
        let played = Played::new(seed, &mut random, storage.clone(), job.clone());
        let broken = played.play(&mut random).await;
        unlucky += broken.unlucky;
        for (rule, how) in [
            ("never stuck", broken.stuck),
            ("never wrongly blamed", broken.wrongly_blamed),
            ("nothing lost or done twice", broken.lost_or_done_twice),
            ("bounded", broken.unbounded),
        ] {
            if let Some(how) = how {
                found.entry(rule).or_default().push((seed, how));
            }
        }
    }
    println!("healthy units kept as they were after that many outages: {unlucky}");
    for (rule, worlds) in &found {
        println!("broken: {rule}, in {} worlds. The first:", worlds.len());
        for (seed, how) in worlds.iter().take(3) {
            println!("  world {seed}: {how}");
        }
    }
    assert!(found.is_empty(), "rules were broken, see above");
}

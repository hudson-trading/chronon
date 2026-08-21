//! Generated-GSYM cache runtime and isolated converter worker.

use chronon_native_engine::{
    debug_directories_from_environment, debuginfod_cache_directory, GsymBuildQueue,
    GsymBuildRequest, GsymCacheRequest, GsymCacheSession,
};
use gsym::convert::{ConversionOptions, ElfConverter};
use gsym_cache::{
    BuildId, ByteLimit, Cache, CacheEpoch, EntryLimit, FailureKind, PopulationOutcome, PrunePolicy,
};
use rustix::process::{Resource, Rlimit, Signal};
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::num::NonZeroUsize;
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const CACHE_EPOCH: CacheEpoch = CacheEpoch::new(1);
const CACHE_ENV: &str = "CHRONON_GSYM_CACHE_DIR";
const HIDDEN_WORKER_COMMAND: &str = "__chronon-gsym-worker";
const QUEUE_CAPACITY: usize = 256;
const WORKER_TIMEOUT: Duration = Duration::from_secs(120);
const BUSY_WAIT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const MAX_CACHE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_CACHE_ENTRIES: u64 = 10_000;
const MAX_WORKER_ADDRESS_SPACE: u64 = 4 * 1024 * 1024 * 1024;
const MAX_WORKER_OUTPUT: u64 = 4 * 1024 * 1024 * 1024;
const MAX_WORKER_CPU_SECONDS: u64 = 90;
const MISSING_DEBUG_TTL: Duration = Duration::from_secs(5 * 60);
const PRUNE_INTERVAL: u64 = 64;
const PRUNE_BYTES: u64 = 512 * 1024 * 1024;

type WorkerResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

static STARTED: OnceLock<()> = OnceLock::new();

pub(crate) fn start() {
    STARTED.get_or_init(start_inner);
}

fn start_inner() {
    let cache = match cache_from_environment() {
        Ok(cache) => cache,
        Err(error) => {
            tracing::warn!(target: "chronon::gsym_cache", %error, "GSYM cache is unavailable");
            return;
        }
    };
    let capacity = NonZeroUsize::new(QUEUE_CAPACITY).expect("queue capacity is nonzero");
    let (session, queue) = GsymCacheSession::new(cache, capacity);
    let (start, ready) = std::sync::mpsc::sync_channel(0);
    if let Err(error) = std::thread::Builder::new()
        .name("chronon-gsym".into())
        .spawn(move || {
            if ready.recv().is_ok() {
                run_scheduler(queue);
            }
        })
    {
        tracing::warn!(target: "chronon::gsym_cache", %error, "could not start the GSYM cache worker");
        return;
    }
    if session.install().is_err() {
        tracing::debug!(target: "chronon::gsym_cache", "a GSYM cache session is already installed");
        return;
    }
    if start.send(()).is_err() {
        tracing::warn!(target: "chronon::gsym_cache", "could not start the GSYM cache worker");
    }
}

fn cache_from_environment() -> gsym_cache::Result<Cache> {
    match std::env::var_os(CACHE_ENV).filter(|value| !value.is_empty()) {
        Some(root) => Cache::open(root, CACHE_EPOCH),
        None => Cache::open_xdg("chronon", CACHE_EPOCH),
    }
}

fn run_scheduler(queue: GsymBuildQueue) {
    let mut publications_since_prune = 0_u64;
    let mut bytes_since_prune = 0_u64;
    while let Ok(request) = queue.recv() {
        match request {
            GsymCacheRequest::RecordAccess(build_id) => {
                if let Err(error) = queue.session().cache().record_access(&build_id) {
                    tracing::debug!(target: "chronon::gsym_cache", %build_id, %error, "could not record GSYM cache access");
                }
            }
            GsymCacheRequest::Build(request) => {
                let build_id = request.build_id().clone();
                let should_prune = publications_since_prune == 0
                    || publications_since_prune >= PRUNE_INTERVAL
                    || bytes_since_prune >= PRUNE_BYTES;
                let published_bytes =
                    run_conversion_child(queue.session().cache(), &request, should_prune);
                if let Some(bytes) = published_bytes {
                    publications_since_prune = if should_prune {
                        1
                    } else {
                        publications_since_prune.saturating_add(1)
                    };
                    bytes_since_prune = if should_prune {
                        bytes
                    } else {
                        bytes_since_prune.saturating_add(bytes)
                    };
                }
                queue.finish(&build_id, published_bytes.is_some());
            }
        }
    }
}

fn run_conversion_child(
    cache: &Cache,
    request: &GsymBuildRequest,
    should_prune: bool,
) -> Option<u64> {
    let started = Instant::now();
    let mut command = Command::new("/proc/self/exe");
    command
        .arg(HIDDEN_WORKER_COMMAND)
        .arg(cache.root())
        .arg(u32::from(cache.epoch()).to_string())
        .arg(request.build_id().to_string())
        .arg(request.image())
        .arg(std::process::id().to_string())
        .arg(u8::from(should_prune).to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            tracing::debug!(target: "chronon::gsym_cache", image = %request.image().display(), %error, "could not start GSYM conversion");
            return None;
        }
    };
    let exited_successfully = wait_for_child(&mut child, WORKER_TIMEOUT);
    let published_bytes = exited_successfully
        .then(|| {
            cache
                .lookup(request.build_id())
                .ok()
                .flatten()
                .map(|entry| entry.len())
        })
        .flatten();
    if !exited_successfully {
        record_resource_failure(cache, request.build_id());
    }
    tracing::debug!(
        target: "chronon::gsym_cache",
        module = %request.image().display(),
        build_id = %request.build_id(),
        elapsed_ms = started.elapsed().as_millis(),
        success = published_bytes.is_some(),
        "GSYM conversion worker finished"
    );
    published_bytes
}

fn wait_for_child(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL_INTERVAL),
            Ok(None) => {
                drop(child.kill());
                drop(child.wait());
                return false;
            }
            Err(_) => {
                drop(child.kill());
                drop(child.wait());
                return false;
            }
        }
    }
}

pub(crate) fn dispatch_hidden_worker() -> Option<ExitCode> {
    let mut arguments = std::env::args_os();
    let _program = arguments.next();
    if arguments.next().as_deref() != Some(OsStr::new(HIDDEN_WORKER_COMMAND)) {
        return None;
    }
    let result = worker_main(arguments.collect());
    if let Err(error) = result {
        eprintln!("chronon GSYM worker: {error}");
        return Some(ExitCode::FAILURE);
    }
    Some(ExitCode::SUCCESS)
}

fn worker_main(arguments: Vec<OsString>) -> WorkerResult<()> {
    let [root, epoch, build_id, image, parent_pid, should_prune]: [OsString; 6] =
        arguments.try_into().map_err(|_| {
            "invalid GSYM worker invocation: expected cache root, epoch, build ID, image, parent PID, and prune flag"
        })?;
    let parent_pid = parent_pid
        .to_str()
        .ok_or("parent PID is not UTF-8")?
        .parse::<u32>()?;
    let should_prune = should_prune == "1";
    configure_worker(parent_pid)?;
    let epoch = epoch
        .to_str()
        .ok_or("cache epoch is not UTF-8")?
        .parse::<u32>()?;
    let build_id = build_id
        .to_str()
        .ok_or("build ID is not UTF-8")?
        .parse::<BuildId>()?;
    populate(
        &Cache::open(root, CacheEpoch::new(epoch))?,
        &build_id,
        Path::new(&image),
        should_prune,
    )
}

fn configure_worker(expected_parent: u32) -> WorkerResult<()> {
    let _ = rustix::process::nice(19);
    rustix::process::set_parent_process_death_signal(Some(Signal::TERM))?;
    if rustix::process::getppid().map(|pid| pid.as_raw_nonzero().get() as u32)
        != Some(expected_parent)
    {
        return Err("GSYM worker parent exited during startup".into());
    }
    std::thread::spawn(|| {
        std::thread::sleep(WORKER_TIMEOUT);
        std::process::exit(124);
    });
    cap_resource(Resource::Core, 0)?;
    cap_resource(Resource::Cpu, MAX_WORKER_CPU_SECONDS)?;
    cap_resource(Resource::As, MAX_WORKER_ADDRESS_SPACE)?;
    cap_resource(Resource::Fsize, MAX_WORKER_OUTPUT)?;
    Ok(())
}

fn cap_resource(resource: Resource, limit: u64) -> std::io::Result<()> {
    Ok(rustix::process::setrlimit(
        resource,
        tightened_limit(rustix::process::getrlimit(resource), limit),
    )?)
}

fn tightened_limit(current: Rlimit, requested: u64) -> Rlimit {
    let maximum = current
        .maximum
        .map_or(requested, |maximum| maximum.min(requested));
    Rlimit {
        current: Some(
            current
                .current
                .map_or(maximum, |current| current.min(maximum)),
        ),
        maximum: Some(maximum),
    }
}

fn populate(
    cache: &Cache,
    build_id: &BuildId,
    image: &Path,
    should_prune: bool,
) -> WorkerResult<()> {
    let deadline = Instant::now() + BUSY_WAIT;
    let population = loop {
        match cache.try_begin_population(build_id)? {
            PopulationOutcome::Present(_) => {
                if should_prune {
                    prune(cache);
                }
                return Ok(());
            }
            PopulationOutcome::Suppressed(_) => return Ok(()),
            PopulationOutcome::Acquired(population) => break population,
            PopulationOutcome::Busy if Instant::now() < deadline => {
                std::thread::sleep(POLL_INTERVAL);
            }
            PopulationOutcome::Busy => return Err("timed out waiting to populate GSYM".into()),
        }
    };
    let report = match converter().convert_path(image) {
        Ok(report) => report,
        Err(error) => {
            let (kind, lifetime) = conversion_failure(&error);
            population.record_failure_for(kind, lifetime)?;
            return Err(error.into());
        }
    };
    if report.stats.dwarf_functions == 0 {
        population.record_failure_for(FailureKind::MissingInput, MISSING_DEBUG_TTL)?;
        return Err("conversion found no DWARF functions".into());
    }
    let mut writer = population.into_writer()?;
    if let Err(error) = report.builder.write_to(&mut writer) {
        let (kind, lifetime) = conversion_failure(&error);
        writer.record_failure_for(kind, lifetime)?;
        return Err(error.into());
    }
    drop(writer.publish()?.into_entry());
    if should_prune {
        prune(cache);
    }
    Ok(())
}

fn converter() -> ElfConverter {
    let options = ConversionOptions {
        debug_directories: debug_directories_from_environment(),
        debuginfod_cache: debuginfod_cache_directory(),
        ..ConversionOptions::default()
    };
    ElfConverter::new(options)
}

fn conversion_failure(error: &gsym::Error) -> (FailureKind, Duration) {
    match error {
        gsym::Error::Io(_) | gsym::Error::IoAtPath { .. } => {
            (FailureKind::TransientIo, Duration::from_secs(30))
        }
        gsym::Error::NotElf { .. } => (
            FailureKind::UnsupportedInput,
            Duration::from_secs(24 * 60 * 60),
        ),
        _ => (
            FailureKind::MalformedInput,
            Duration::from_secs(24 * 60 * 60),
        ),
    }
}

fn record_resource_failure(cache: &Cache, build_id: &BuildId) {
    if let Ok(PopulationOutcome::Acquired(population)) = cache.try_begin_population(build_id) {
        drop(
            population
                .record_failure_for(FailureKind::ResourceExhausted, Duration::from_secs(10 * 60)),
        );
    }
}

fn prune(cache: &Cache) {
    let bytes = ByteLimit::new(MAX_CACHE_BYTES).expect("cache byte limit is nonzero");
    let entries = EntryLimit::new(MAX_CACHE_ENTRIES).expect("cache entry limit is nonzero");
    let policy = PrunePolicy::new(bytes).max_entries(entries);
    if let Err(error) = cache.prune(policy) {
        tracing::debug!(target: "chronon::gsym_cache", %error, "GSYM cache pruning failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_limits_never_raise_inherited_limits() {
        assert_eq!(
            tightened_limit(
                Rlimit {
                    current: Some(1),
                    maximum: Some(8),
                },
                4,
            ),
            Rlimit {
                current: Some(1),
                maximum: Some(4),
            }
        );
        assert_eq!(
            tightened_limit(
                Rlimit {
                    current: None,
                    maximum: None,
                },
                4,
            ),
            Rlimit {
                current: Some(4),
                maximum: Some(4),
            }
        );
    }
}

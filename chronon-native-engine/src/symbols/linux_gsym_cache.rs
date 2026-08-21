use gsym_cache::{BuildId, Cache};
use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

static INSTALLED_SESSION: OnceLock<GsymCacheSession> = OnceLock::new();

#[derive(Clone)]
pub struct GsymCacheSession {
    inner: Arc<SessionInner>,
}

struct SessionInner {
    cache: Arc<Cache>,
    sender: SyncSender<GsymCacheRequest>,
    generation: AtomicU64,
    deferred_capacity: usize,
    state: Mutex<SessionState>,
}

#[derive(Default)]
struct SessionState {
    pending: HashSet<BuildId>,
    deferred: VecDeque<GsymBuildRequest>,
    published: Vec<BuildId>,
}

pub struct GsymBuildQueue {
    receiver: Receiver<GsymCacheRequest>,
    session: GsymCacheSession,
}

#[derive(Debug)]
#[must_use]
pub enum GsymCacheRequest {
    Build(GsymBuildRequest),
    RecordAccess(BuildId),
}

#[derive(Debug)]
pub struct GsymBuildRequest {
    build_id: BuildId,
    image: PathBuf,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BuildRequestOutcome {
    Queued,
    Deferred,
    AlreadyPending,
    Full,
    Disconnected,
}

impl GsymCacheSession {
    #[must_use]
    pub fn new(cache: Cache, queue_capacity: NonZeroUsize) -> (Self, GsymBuildQueue) {
        let (sender, receiver) = std::sync::mpsc::sync_channel(queue_capacity.get());
        let session = Self {
            inner: Arc::new(SessionInner {
                cache: Arc::new(cache),
                sender,
                generation: AtomicU64::new(0),
                deferred_capacity: queue_capacity.get(),
                state: Mutex::new(SessionState::default()),
            }),
        };
        let queue = GsymBuildQueue {
            receiver,
            session: session.clone(),
        };
        (session, queue)
    }

    /// Installs the cache session used by newly created Linux symbolizers.
    ///
    /// A process has one generated-GSYM namespace. Returning the session on
    /// failure lets an embedding application recover if another component
    /// installed it first.
    pub fn install(self) -> Result<(), Self> {
        INSTALLED_SESSION.set(self)
    }

    pub(crate) fn installed() -> Option<Self> {
        INSTALLED_SESSION.get().cloned()
    }

    #[must_use]
    pub fn cache(&self) -> &Cache {
        &self.inner.cache
    }

    pub(crate) fn request_build(&self, build_id: BuildId, image: &Path) -> BuildRequestOutcome {
        let mut state = self.state();
        if !state.pending.insert(build_id.clone()) {
            return BuildRequestOutcome::AlreadyPending;
        }
        let request = GsymCacheRequest::Build(GsymBuildRequest {
            build_id: build_id.clone(),
            image: image.to_path_buf(),
        });
        match self.inner.sender.try_send(request) {
            Ok(()) => BuildRequestOutcome::Queued,
            Err(TrySendError::Full(GsymCacheRequest::Build(request)))
                if state.deferred.len() < self.inner.deferred_capacity =>
            {
                state.deferred.push_back(request);
                BuildRequestOutcome::Deferred
            }
            Err(TrySendError::Full(_)) => {
                state.pending.remove(&build_id);
                BuildRequestOutcome::Full
            }
            Err(TrySendError::Disconnected(_)) => {
                state.pending.remove(&build_id);
                BuildRequestOutcome::Disconnected
            }
        }
    }

    pub(crate) fn record_access(&self, build_id: &BuildId) {
        drop(
            self.inner
                .sender
                .try_send(GsymCacheRequest::RecordAccess(build_id.clone())),
        );
    }

    pub(crate) fn generation(&self) -> u64 {
        self.inner.generation.load(Ordering::Acquire)
    }

    pub(crate) fn published_after(&self, generation: u64) -> Vec<BuildId> {
        self.state()
            .published
            .iter()
            .skip(usize::try_from(generation).unwrap_or(usize::MAX))
            .cloned()
            .collect()
    }

    fn state(&self) -> MutexGuard<'_, SessionState> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn finish(&self, build_id: &BuildId, published: bool) {
        let mut state = self.state();
        if !published {
            state.pending.remove(build_id);
            return;
        }
        state.pending.remove(build_id);
        state.published.push(build_id.clone());
        let generation = u64::try_from(state.published.len()).unwrap_or(u64::MAX);
        self.inner.generation.store(generation, Ordering::Release);
    }
}

impl fmt::Debug for GsymCacheSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GsymCacheSession")
            .field("root", &self.cache().root())
            .field("epoch", &self.cache().epoch())
            .field("generation", &self.generation())
            .finish_non_exhaustive()
    }
}

impl GsymBuildQueue {
    pub fn recv(&self) -> Result<GsymCacheRequest, std::sync::mpsc::RecvError> {
        if let Some(request) = self.session.state().deferred.pop_front() {
            return Ok(GsymCacheRequest::Build(request));
        }
        self.receiver.recv()
    }

    pub fn finish(&self, build_id: &BuildId, published: bool) {
        self.session.finish(build_id, published);
    }

    #[must_use]
    pub fn session(&self) -> &GsymCacheSession {
        &self.session
    }
}

impl GsymBuildRequest {
    #[must_use]
    pub fn build_id(&self) -> &BuildId {
        &self.build_id
    }

    #[must_use]
    pub fn image(&self) -> &Path {
        &self.image
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn requests_are_deduplicated_and_publications_are_multicast() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache::open(directory.path().join("cache"), 1_u32.into()).unwrap();
        let (session, queue) = GsymCacheSession::new(cache, NonZeroUsize::new(2).unwrap());
        let build_id = BuildId::new([0x12, 0x34]).unwrap();

        assert_eq!(
            session.request_build(build_id.clone(), Path::new("/first")),
            BuildRequestOutcome::Queued
        );
        assert_eq!(
            session.request_build(build_id.clone(), Path::new("/second")),
            BuildRequestOutcome::AlreadyPending
        );
        let GsymCacheRequest::Build(request) = queue.recv().unwrap() else {
            panic!("expected a build request");
        };
        assert_eq!(request.build_id(), &build_id);
        assert_eq!(request.image(), Path::new("/first"));
        assert!(queue
            .receiver
            .recv_timeout(Duration::from_millis(10))
            .is_err());

        queue.finish(&build_id, true);
        assert_eq!(session.generation(), 1);
        assert_eq!(session.published_after(0), [build_id]);
        assert!(session.published_after(1).is_empty());
    }

    #[test]
    fn build_requests_never_block_when_the_queue_cannot_accept_them() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache::open(directory.path().join("cache"), 1_u32.into()).unwrap();
        let (session, queue) = GsymCacheSession::new(cache, NonZeroUsize::new(1).unwrap());
        let first = BuildId::new([1]).unwrap();
        let second = BuildId::new([2]).unwrap();

        assert_eq!(
            session.request_build(first, Path::new("/first")),
            BuildRequestOutcome::Queued
        );
        assert_eq!(
            session.request_build(second.clone(), Path::new("/second")),
            BuildRequestOutcome::Deferred
        );
        let third = BuildId::new([3]).unwrap();
        assert_eq!(
            session.request_build(third, Path::new("/third")),
            BuildRequestOutcome::Full
        );
        let GsymCacheRequest::Build(request) = queue.recv().unwrap() else {
            panic!("expected deferred build request");
        };
        assert_eq!(request.build_id(), &second);
        assert_eq!(request.image(), Path::new("/second"));
        drop(queue);
        let fourth = BuildId::new([4]).unwrap();
        assert_eq!(
            session.request_build(fourth, Path::new("/fourth")),
            BuildRequestOutcome::Disconnected
        );
    }
}

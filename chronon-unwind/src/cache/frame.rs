//! Per-thread frame-stack cache for the Python walker.
//!
//! Reading a stack still costs parsing and copying frames even when stack chunks
//! can be fetched in bulk. Most samples see the same stack as the previous one,
//! so we bookmark each thread: before walking a
//! new top, the profiler writes its address into
//! `tstate->last_profiled_frame`, and `CPython` moves the bookmark to the
//! parent (bumping `last_profiled_frame_seq`) whenever the bookmarked frame
//! pops during frame return, generator suspension (`YIELD_VALUE`,
//! `RETURN_GENERATOR`), and generator teardown. The pair `(frame, seq)` is
//! the *anchor*; all dedicated anchor I/O lives in `python::stack::anchor`.
//!
//! A sample is: classify -> arm -> walk -> gate -> commit (`python::stack::frames`).
//!
//! * [`FrameCache::classify`] (pure, no I/O) looks for the anchor frame in
//!   this thread's slot. Found at index `i` with `seq` advanced by exactly
//!   the number of real (non-synthetic) frames above the match: plan a reuse
//!   of `slot[i+1..]`. It is a full hit when no real frame precedes the match.
//!   Anything else walks the whole stack.
//! * The walker re-reads `[top ..= anchor.frame]` from the target. The
//!   matched frame is never served from cache because its line number moves while
//!   it executes; only its callers are frozen.
//! * The *gate*: after all remote reads, re-read the anchor and compare with
//!   the value classify used. This is a seqlock
//!   reader whose writer doesn't know it exists. Equal means no bookmarked
//!   frame popped during our reads, so the planned splice is consistent; the
//!   seq check makes frame-address reuse (ABA) visible. On mismatch the
//!   snapshot is returned as an uncached walk and is never stored.
//! * [`FrameCache::commit`] splices fresh + cached frames into the slot in
//!   place. Chains that outgrow a slot are still served (fresh scratch plus
//!   the retained tail) but the store is refused and counted.
//!
//! Invariants:
//! * Equivalence: complete cache-on and cache-off walks produce identical samples.
//! * Failed or incomplete walks store nothing. A failed reuse proof, or a
//!   failed walk that wrote a new bookmark, clears the bookmark.
//! * A newly selected top is bookmarked before its frame bytes are read. The
//!   commit gate checks that bookmark, its sequence, and the top together, so
//!   CPython cannot miss a return between validation and bookmark creation.
//! * Slots are keyed by thread-state address. A recycled tstate is safe:
//!   `CPython` zero-initializes both anchor fields on every allocation path,
//!   so a fresh thread cannot present a matching anchor before this cache
//!   overwrites the stale slot in the same sample that first bookmarks it.
//! * Eviction is pressure-only: storing for a slotless thread evicts the
//!   least-recently-stamped slot, but never one stamped this epoch or the
//!   previous one (a colder cadence would thrash all threads when more
//!   threads than slots are live).

use std::cell::Cell;
use std::num::NonZeroUsize;
use std::rc::Rc;

use crate::types::FrameInfo;
use chronon_python_engine::EntryFrameState;
use chronon_python_engine::{FrameAddr, ThreadStateAddr};

const DEFAULT_MAX_THREADS: NonZeroUsize = NonZeroUsize::new(32).unwrap();
/// Frames stored per slot. Sized above the walker's frame budget so ordinary
/// completed walks fit; synthetic-heavy chains beyond it are served from
/// scratch, refused with an `overflows` count, and simply not cached.
const DEFAULT_MAX_FRAMES: NonZeroUsize =
    NonZeroUsize::new(crate::python::stack::frames::MAX_WALK_FRAMES + 512).unwrap();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameCacheAnchor {
    pub(crate) frame: FrameAddr,
    pub(crate) sequence: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameCacheConfig {
    pub max_threads: NonZeroUsize,
    pub max_frames: NonZeroUsize,
}

impl Default for FrameCacheConfig {
    fn default() -> Self {
        Self {
            max_threads: DEFAULT_MAX_THREADS,
            max_frames: DEFAULT_MAX_FRAMES,
        }
    }
}

/// Why a sample could not reuse cached frames. Each cause has its own
/// counter in [`FrameCacheStats`] (see [`FrameCacheStats::cause`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MissCause {
    /// The thread has no live bookmark (first sample, error poison, or a
    /// fresh tstate).
    NoAnchor,
    /// No slot for this thread-state address.
    NoSlot,
    /// The anchor was not found in the slot with a consistent sequence: the
    /// stack changed in a way the bookmark did not track.
    SeqMoved,
    /// The commit-gate re-read saw the anchor move during our reads.
    AnchorRaced,
    /// The matched frame's freshly-read parent pointer disagreed with the
    /// one recorded at store time. The bookmark sits on a recycled frame
    /// address.
    StopParentMismatch,
    /// A reuse walk ran to the base without meeting the anchor frame.
    StopNotReached,
    /// `tstate->current_frame` moved during the walk: the recorded chain
    /// started from a stale top pointer, so it may interleave dead frame
    /// bytes with the live chain. Emitted (cache-off emits the same torn
    /// walk) but never stored or bookmarked. A stored mixed chain
    /// would be served as a valid tail for many samples.
    TopMoved,
    /// The sample's consistency could not be established: the bookmark
    /// write, the chunk-seal read, or a gate read failed outright (a
    /// failed read, or a target racing those operations). Emitted, never
    /// stored. A high count means the cache cannot reliably store.
    Unproven,
    /// The walk did not reach the expected base frame. The partial frames are
    /// rejected, the reason is retained, and nothing is cached.
    WalkIncomplete,
}

impl MissCause {
    /// Every cause, in display order.
    pub const ALL: [MissCause; 9] = [
        MissCause::NoAnchor,
        MissCause::NoSlot,
        MissCause::SeqMoved,
        MissCause::AnchorRaced,
        MissCause::StopParentMismatch,
        MissCause::StopNotReached,
        MissCause::TopMoved,
        MissCause::Unproven,
        MissCause::WalkIncomplete,
    ];

    /// Stable machine-readable name (statistics output keys).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            MissCause::NoAnchor => "no_anchor",
            MissCause::NoSlot => "no_slot",
            MissCause::SeqMoved => "seq_moved",
            MissCause::AnchorRaced => "anchor_races",
            MissCause::StopParentMismatch => "stop_parent_mismatch",
            MissCause::StopNotReached => "stop_not_reached",
            MissCause::TopMoved => "top_moved",
            MissCause::Unproven => "unproven",
            MissCause::WalkIncomplete => "walk_incomplete",
        }
    }
}

#[derive(Debug, Default)]
pub struct FrameCacheStats {
    pub hits: u64,
    pub partial_hits: u64,
    /// Total walk (miss) samples; [`Self::cause`] breaks it down. Exactly
    /// one cause is recorded per miss, so the causes sum to `misses`.
    pub misses: u64,
    pub frames_from_cache: u64,
    by_cause: [u64; MissCause::ALL.len()],
    /// Slots evicted under pressure.
    pub evictions: u64,
    /// Stores refused because every slot was stamped too recently to evict.
    pub evict_refused: u64,
    /// Stores refused because the chain outgrew the slot capacity.
    pub overflows: u64,
}

impl FrameCacheStats {
    /// Misses attributed to `cause`.
    #[must_use]
    pub fn cause(&self, cause: MissCause) -> u64 {
        self.by_cause[cause as usize]
    }
}

/// What to do for one thread's sample, decided by [`FrameCache::classify`].
/// `Copy` on purpose: no borrow crosses the walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plan {
    Walk {
        cause: MissCause,
    },
    /// Walk `[top ..= anchor.frame]`, then splice `slot[match_idx + 1..]`.
    Reuse(ReusePlan),
}

/// Where a reuse splices from. `match_idx == 0` is a full hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReusePlan {
    slot: usize,
    match_idx: usize,
}

/// Result of [`FrameCache::commit`]: a `Copy` record locating the sample's
/// frames; [`FrameCache::cached_slice`] turns it into a borrowed slice.
#[derive(Debug, Clone, Copy)]
#[must_use = "the stored flag determines whether the bookmark remains armed"]
pub(crate) struct CommitResult {
    pub(crate) stored: bool,
    /// Slot holding the cached tail; meaningless when `cached_len == 0`.
    slot: usize,
    cached_start: usize,
    cached_len: usize,
    /// True when this commit left the slot content untouched (a prefix-only
    /// full-hit refresh), the only commit shape allowed to mint a snapshot.
    snapshot_worthy: bool,
}

impl CommitResult {
    /// No cached tail to serve; `stored` says whether the walk was stored.
    const EMPTY: Self = Self {
        stored: false,
        slot: 0,
        cached_start: 0,
        cached_len: 0,
        snapshot_worthy: false,
    };

    /// First index of the slot chain (see [`FrameCache::shared_chain`]) that
    /// belongs to this sample's cached tail.
    pub(crate) fn cached_start(self) -> usize {
        self.cached_start
    }
}

struct Slot {
    tstate: ThreadStateAddr,
    anchor_seq: usize,
    /// Epoch stamp of the last store; the eviction clock.
    epoch: u64,
    /// `addrs[i]` and `parents[i]` describe `frames[i]`; synthetic frames
    /// carry NULL in both. `parents` records each frame's raw `previous`
    /// pointer at store time, including interpreter-owned shim frames the
    /// walker skips, so the walk-stop cross-check compares like with like.
    frames: Vec<FrameInfo>,
    addrs: Vec<FrameAddr>,
    parents: Vec<FrameAddr>,
    /// Cumulative walked-frame count at each emitted frame. This preserves
    /// skipped interpreter frames, which still count toward the hard limit.
    depths: Vec<usize>,
    walked_frames: usize,
    /// Shared copy of `frames`, minted lazily on the first full hit after a
    /// store and invalidated by any content mutation. Consecutive full hits
    /// on an unchanged stack, the dominant steady state, hand consumers an
    /// `Rc` bump instead of an O(depth) copy.
    snapshot: Option<Rc<Vec<FrameInfo>>>,
}

#[derive(Default)]
struct FrameLinks {
    addrs: Vec<FrameAddr>,
    parents: Vec<FrameAddr>,
    depths: Vec<usize>,
}

enum WalkLinks {
    Untracked(FrameLinks),
    Tracked(FrameLinks),
}

impl Default for WalkLinks {
    fn default() -> Self {
        Self::Untracked(FrameLinks::default())
    }
}

/// One walk's output. Cached walks also retain the address and depth data
/// needed to publish the result. Uncached walks never allocate those arrays.
#[derive(Default)]
pub(crate) struct WalkOutput {
    pub(crate) frames: Vec<FrameInfo>,
    links: WalkLinks,
    pub(crate) walked_frames: usize,
}

impl WalkOutput {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            frames: Vec::new(),
            links: WalkLinks::Tracked(FrameLinks {
                addrs: Vec::with_capacity(capacity),
                parents: Vec::with_capacity(capacity),
                depths: Vec::with_capacity(capacity),
            }),
            walked_frames: 0,
        }
    }

    pub(crate) fn set_cache_backed(&mut self, cache_backed: bool) {
        let is_tracked = matches!(self.links, WalkLinks::Tracked(_));
        if cache_backed == is_tracked {
            return;
        }
        let links = match std::mem::take(&mut self.links) {
            WalkLinks::Untracked(links) | WalkLinks::Tracked(links) => links,
        };
        self.links = if cache_backed {
            WalkLinks::Tracked(links)
        } else {
            WalkLinks::Untracked(links)
        };
    }

    pub(crate) fn clear(&mut self) {
        self.frames.clear();
        let links = match &mut self.links {
            WalkLinks::Untracked(links) | WalkLinks::Tracked(links) => links,
        };
        links.addrs.clear();
        links.parents.clear();
        links.depths.clear();
        self.walked_frames = 0;
    }

    pub(crate) fn push(&mut self, frame: FrameInfo, addr: FrameAddr, parent: FrameAddr) {
        self.frames.push(frame);
        if let WalkLinks::Tracked(links) = &mut self.links {
            links.addrs.push(addr);
            links.parents.push(parent);
            links.depths.push(self.walked_frames);
        }
    }

    pub(crate) fn push_synthetic(&mut self, frame: FrameInfo) {
        self.push(frame, FrameAddr::NULL, FrameAddr::NULL);
    }

    fn links(&self) -> &FrameLinks {
        match &self.links {
            WalkLinks::Tracked(links) => links,
            WalkLinks::Untracked(_) => panic!("cache-backed walks retain frame links"),
        }
    }
}

/// Per-thread frame-stack cache. Pure state: all remote I/O (the anchor
/// protocol) lives with the walker and `python::stack::anchor`.
pub(crate) struct FrameCache {
    slots: Vec<Slot>,
    config: FrameCacheConfig,
    stats: FrameCacheStats,
    epoch: u64,
    /// Threads are enumerated in a stable order; start the scan where the
    /// last lookup matched. A cell so lookups stay `&self`.
    last_hit: Cell<usize>,
}

/// A slot stamped within this many epochs of the current one is never
/// evicted: with more live threads than slots, colder eviction would degrade
/// every thread to a full walk instead of just the newcomers.
const EVICTION_GUARD_EPOCHS: u64 = 2;

impl FrameCache {
    #[must_use]
    pub(crate) fn new(config: FrameCacheConfig) -> Self {
        Self {
            slots: Vec::new(),
            config,
            stats: FrameCacheStats::default(),
            epoch: EVICTION_GUARD_EPOCHS, // start above the guard window
            last_hit: Cell::new(0),
        }
    }

    #[must_use]
    pub(crate) fn stats(&self) -> &FrameCacheStats {
        &self.stats
    }

    /// Advance the eviction clock. Called once per sample by the sampler;
    /// this is the only per-sample lifecycle hook the cache has.
    pub(crate) fn begin_sweep(&mut self) {
        self.epoch += 1;
    }

    fn find(&self, tstate: ThreadStateAddr) -> Option<usize> {
        if tstate.is_null() || self.slots.is_empty() {
            return None;
        }
        let n = self.slots.len();
        let hint = self.last_hit.get().min(n - 1);
        // Wrapping scan from the hint without a per-probe division.
        let found = (hint..n)
            .chain(0..hint)
            .find(|&i| self.slots[i].tstate == tstate)?;
        self.last_hit.set(found);
        Some(found)
    }

    /// Predicted top frame for the vectored thread-state prefetch: the
    /// slot's first real (non-synthetic) frame address.
    #[must_use]
    pub(crate) fn predicted_top_frame(&self, tstate: ThreadStateAddr) -> Option<FrameAddr> {
        let idx = self.find(tstate)?;
        self.slots[idx]
            .addrs
            .iter()
            .copied()
            .find(|addr| !addr.is_null())
    }

    /// Decide how to sample this thread without remote I/O. The match is
    /// computed exactly once.
    #[must_use]
    pub(crate) fn classify(&self, tstate: ThreadStateAddr, anchor: FrameCacheAnchor) -> Plan {
        if anchor.frame.is_null() {
            return Plan::Walk {
                cause: MissCause::NoAnchor,
            };
        }
        let Some(slot_idx) = self.find(tstate) else {
            return Plan::Walk {
                cause: MissCause::NoSlot,
            };
        };
        let slot = &self.slots[slot_idx];

        let Some(match_idx) = slot.addrs.iter().position(|&addr| addr == anchor.frame) else {
            return Plan::Walk {
                cause: MissCause::SeqMoved,
            };
        };
        // The bookmark starts at the slot's first real frame after every
        // store and CPython bumps seq once per real pop, so a match at index
        // i is valid only if seq advanced by exactly the real frames below it.
        let real_pops = slot.addrs[..match_idx]
            .iter()
            .filter(|addr| !addr.is_null())
            .count();
        if slot.anchor_seq.wrapping_add(real_pops) != anchor.sequence {
            return Plan::Walk {
                cause: MissCause::SeqMoved,
            };
        }

        Plan::Reuse(ReusePlan {
            slot: slot_idx,
            match_idx,
        })
    }

    /// The parent address recorded for the matched frame at store time. This is its
    /// raw `previous` pointer, interpreter shims included. A reuse is honored
    /// only if the freshly-read `previous` still equals it; a mismatch means
    /// the bookmark sits on a recycled frame address.
    #[must_use]
    pub(crate) fn reuse_parent_addr(&self, reuse: ReusePlan) -> FrameAddr {
        self.slots[reuse.slot].parents[reuse.match_idx]
    }

    /// Number of frame-chain entries represented by the retained tail,
    /// including interpreter-owned frames skipped by the output.
    #[must_use]
    pub(crate) fn reuse_walk_frame_count(&self, reuse: ReusePlan) -> usize {
        let slot = &self.slots[reuse.slot];
        slot.walked_frames - slot.depths[reuse.match_idx]
    }

    /// Completed native entry metadata for the Python group containing the
    /// matched frame. The marker lives on that group's first Python frame,
    /// which may precede the match in the cached chain.
    #[must_use]
    pub(crate) fn reuse_entry_addr(&self, reuse: ReusePlan) -> Option<FrameAddr> {
        self.slots[reuse.slot].frames[..=reuse.match_idx]
            .iter()
            .rev()
            .map(|frame| frame.entry_frame)
            .find(|state| *state != EntryFrameState::NONE)
            .and_then(EntryFrameState::address)
    }

    /// Record the cause of a walk (or demoted reuse) plan. The per-cause
    /// accounting site; hits are counted in [`FrameCache::commit`].
    pub(crate) fn record_walk(&mut self, cause: MissCause) {
        self.stats.misses += 1;
        self.stats.by_cause[cause as usize] += 1;
    }

    /// Commit one thread's completed walk. Splices the fresh frames into the
    /// slot in place (capacity pre-checked: a refused store leaves the slot
    /// untouched) and stamps the epoch. This is the single mutation and the
    /// single hit-accounting site.
    pub(crate) fn commit(
        &mut self,
        tstate: ThreadStateAddr,
        anchor_seq: usize,
        plan: Plan,
        fresh: &WalkOutput,
    ) -> CommitResult {
        match plan {
            Plan::Reuse(reuse) => self.commit_reuse(reuse, anchor_seq, fresh),
            Plan::Walk { .. } => self.commit_walk(tstate, anchor_seq, fresh),
        }
    }

    fn commit_reuse(
        &mut self,
        reuse: ReusePlan,
        anchor_seq: usize,
        fresh: &WalkOutput,
    ) -> CommitResult {
        let ReusePlan {
            slot: slot_idx,
            match_idx,
        } = reuse;
        let slot = &mut self.slots[slot_idx];
        let links = fresh.links();
        let tail_len = slot.frames.len() - (match_idx + 1);
        let full_hit = slot.addrs[..match_idx].iter().all(|addr| addr.is_null());
        let matched_depth = slot.depths[match_idx];
        let tail_walked_frames = slot.walked_frames - matched_depth;

        // Check capacity before mutation. A refused store must leave the old
        // anchor and slot coherent for the next sample.
        let stored = fresh.frames.len() + tail_len <= self.config.max_frames.get();
        // Leading synthetic frames and the matched leaf are emitted fresh.
        // If that is the whole changed prefix, the cached slot can stay put
        // and keep its shared caller tail.
        let prefix_only_refresh = full_hit
            && fresh.frames.len() == match_idx + 1
            && slot.addrs[..=match_idx] == links.addrs
            && slot.parents[..=match_idx] == links.parents;
        if stored && !prefix_only_refresh {
            // In-place splice: replaces [0..=match_idx] with the fresh
            // frames, shifting the retained tail by the length delta in one
            // memmove. Content changed: drop the snapshot.
            slot.frames
                .splice(0..=match_idx, fresh.frames.iter().cloned());
            slot.addrs
                .splice(0..=match_idx, links.addrs.iter().copied());
            slot.parents
                .splice(0..=match_idx, links.parents.iter().copied());
            slot.depths
                .splice(0..=match_idx, links.depths.iter().copied());
            for depth in &mut slot.depths[fresh.frames.len()..] {
                *depth = fresh.walked_frames + (*depth - matched_depth);
            }
            slot.walked_frames = fresh.walked_frames + tail_walked_frames;
            slot.snapshot = None;
        }
        if stored {
            slot.anchor_seq = anchor_seq;
        } else {
            self.stats.overflows += 1;
        }
        // Stored or refused, the sample served the cached tail. It counts as
        // the reuse it was, and the slot stays off the eviction menu.
        slot.epoch = self.epoch;
        if full_hit {
            self.stats.hits += 1;
        } else {
            self.stats.partial_hits += 1;
        }
        self.stats.frames_from_cache += tail_len as u64;

        CommitResult {
            stored,
            slot: slot_idx,
            // Post-splice positions when stored, original ones when refused.
            cached_start: if stored {
                fresh.frames.len()
            } else {
                match_idx + 1
            },
            cached_len: tail_len,
            snapshot_worthy: stored && prefix_only_refresh,
        }
    }

    fn commit_walk(
        &mut self,
        tstate: ThreadStateAddr,
        anchor_seq: usize,
        fresh: &WalkOutput,
    ) -> CommitResult {
        let links = fresh.links();
        if fresh.frames.len() > self.config.max_frames.get() {
            self.stats.overflows += 1;
            return CommitResult::EMPTY;
        }
        let Some(slot_idx) = self.slot_for_store(tstate) else {
            self.stats.evict_refused += 1;
            return CommitResult::EMPTY;
        };

        let slot = &mut self.slots[slot_idx];
        slot.tstate = tstate;
        slot.anchor_seq = anchor_seq;
        slot.epoch = self.epoch;
        slot.frames.clear();
        slot.frames.extend_from_slice(&fresh.frames);
        slot.addrs.clear();
        slot.addrs.extend_from_slice(&links.addrs);
        slot.parents.clear();
        slot.parents.extend_from_slice(&links.parents);
        slot.depths.clear();
        slot.depths.extend_from_slice(&links.depths);
        slot.walked_frames = fresh.walked_frames;
        slot.snapshot = None;
        self.last_hit.set(slot_idx);

        CommitResult {
            stored: true,
            ..CommitResult::EMPTY
        }
    }

    /// Find or make room for a store to `tstate`: existing slot, then a free
    /// one, then evict the min-epoch slot, except one stamped this epoch
    /// or the previous (with more live threads than slots, colder eviction
    /// would degrade every thread to a full walk instead of just the
    /// newcomers).
    fn slot_for_store(&mut self, tstate: ThreadStateAddr) -> Option<usize> {
        if let Some(idx) = self.find(tstate) {
            return Some(idx);
        }
        if self.slots.len() < self.config.max_threads.get() {
            self.slots.push(Slot {
                tstate,
                anchor_seq: 0,
                epoch: self.epoch,
                frames: Vec::new(),
                addrs: Vec::new(),
                parents: Vec::new(),
                depths: Vec::new(),
                walked_frames: 0,
                snapshot: None,
            });
            return Some(self.slots.len() - 1);
        }
        let victim = (0..self.slots.len()).min_by_key(|&i| self.slots[i].epoch)?;
        if self.slots[victim].epoch + EVICTION_GUARD_EPOCHS > self.epoch {
            return None;
        }
        self.stats.evictions += 1;
        Some(victim)
    }

    /// The cached half of this sample's stack: the retained slot tail
    /// (post-splice positions when stored, original positions when the store
    /// was refused). The fresh half lives in the walker's scratch.
    #[must_use]
    pub(crate) fn cached_slice(&self, result: CommitResult) -> &[FrameInfo] {
        if result.cached_len == 0 {
            return &[];
        }
        let start = result.cached_start;
        &self.slots[result.slot].frames[start..start + result.cached_len]
    }

    /// A shared handle to the whole slot chain, minted lazily (one O(depth)
    /// copy) on the first prefix-only full hit after a store and reused across
    /// consecutive full hits. `result.cached_start` indexes into it. Returns
    /// `None` for commits that spliced or were refused. The caller copies
    /// the tail instead, which for a partial hit is cheaper than minting a
    /// whole-chain snapshot the next splice would invalidate anyway.
    #[must_use]
    pub(crate) fn shared_chain(&mut self, result: CommitResult) -> Option<Rc<Vec<FrameInfo>>> {
        if result.cached_len == 0 || !result.snapshot_worthy {
            return None;
        }
        let slot = &mut self.slots[result.slot];
        Some(Rc::clone(
            slot.snapshot
                .get_or_insert_with(|| Rc::new(slot.frames.clone())),
        ))
    }
}

impl Default for FrameCache {
    fn default() -> Self {
        Self::new(FrameCacheConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chronon_python_engine::LocationInfo;

    fn walk(frames: &[FrameInfo], addrs: &[FrameAddr], parents: &[FrameAddr]) -> WalkOutput {
        let mut walked_frames = 0;
        let depths = addrs
            .iter()
            .map(|addr| {
                if !addr.is_null() {
                    walked_frames += 1;
                }
                walked_frames
            })
            .collect();
        WalkOutput {
            frames: frames.to_vec(),
            links: WalkLinks::Tracked(FrameLinks {
                addrs: addrs.to_vec(),
                parents: parents.to_vec(),
                depths,
            }),
            walked_frames,
        }
    }

    fn frame(name: &str) -> FrameInfo {
        FrameInfo {
            file_name: "test.py".into(),
            location: LocationInfo::default(),
            func_name: name.into(),
            opcode: None,
            entry_frame: EntryFrameState::NONE,
            basename_start: 0,
        }
    }

    fn addr(value: usize) -> FrameAddr {
        FrameAddr::new(value)
    }

    fn tstate(value: usize) -> ThreadStateAddr {
        ThreadStateAddr::new(value)
    }

    fn config(max_threads: usize, max_frames: usize) -> FrameCacheConfig {
        FrameCacheConfig {
            max_threads: NonZeroUsize::new(max_threads).unwrap(),
            max_frames: NonZeroUsize::new(max_frames).unwrap(),
        }
    }

    fn anchor(frame: usize, seq: usize) -> FrameCacheAnchor {
        FrameCacheAnchor {
            frame: addr(frame),
            sequence: seq,
        }
    }

    fn names(fresh: &[FrameInfo], cached: &[FrameInfo]) -> Vec<String> {
        fresh
            .iter()
            .chain(cached.iter())
            .map(|f| f.func_name.to_string())
            .collect()
    }

    /// Store a full walk of `(name, addr, parent)` entries. `parent` is the
    /// frame's raw `previous` pointer. For realistic chains the deepest
    /// entry's parent is an interpreter shim address, not NULL.
    fn store_walk(
        cache: &mut FrameCache,
        ts: ThreadStateAddr,
        seq: usize,
        entries: &[(&str, usize, usize)],
    ) -> CommitResult {
        let frames: Vec<FrameInfo> = entries.iter().map(|(n, _, _)| frame(n)).collect();
        let addrs: Vec<FrameAddr> = entries.iter().map(|(_, a, _)| addr(*a)).collect();
        let parents: Vec<FrameAddr> = entries.iter().map(|(_, _, p)| addr(*p)).collect();
        cache.commit(
            ts,
            seq,
            Plan::Walk {
                cause: MissCause::NoSlot,
            },
            &walk(&frames, &addrs, &parents),
        )
    }

    /// Interpreter-owned entry-shim address: real chains bottom out here.
    const SHIM: usize = 0xDEAD_0000;

    #[test]
    fn classify_no_anchor_no_slot_and_not_found() {
        let mut cache = FrameCache::default();
        assert_eq!(
            cache.classify(tstate(0x10), anchor(0, 0)),
            Plan::Walk {
                cause: MissCause::NoAnchor
            }
        );
        assert_eq!(
            cache.classify(tstate(0x10), anchor(0x1000, 0)),
            Plan::Walk {
                cause: MissCause::NoSlot
            }
        );
        let _ = store_walk(&mut cache, tstate(0x10), 0, &[("leaf", 0x1000, SHIM)]);
        // Anchor address absent from the slot entirely.
        assert_eq!(
            cache.classify(tstate(0x10), anchor(0x9999, 0)),
            Plan::Walk {
                cause: MissCause::SeqMoved
            }
        );
    }

    #[test]
    fn full_hit_roundtrip() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let stored = store_walk(
            &mut cache,
            ts,
            7,
            &[
                ("leaf", 0x1000, 0x2000),
                ("mid", 0x2000, 0x3000),
                ("base", 0x3000, SHIM),
            ],
        );
        assert!(stored.stored);

        // Same top, same seq: full hit at index 0.
        let plan = cache.classify(ts, anchor(0x1000, 7));
        assert_eq!(
            plan,
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 0
            })
        );
        let Plan::Reuse(reuse) = plan else {
            panic!("expected a reuse plan, got {plan:?}");
        };
        assert_eq!(cache.reuse_parent_addr(reuse), addr(0x2000));
        assert_eq!(cache.reuse_walk_frame_count(reuse), 2);

        // Fresh re-read of the leaf; callers come from the slot.
        let fresh = [frame("leaf2")];
        let result = cache.commit(ts, 7, plan, &walk(&fresh, &[addr(0x1000)], &[addr(0x2000)]));
        assert!(result.stored);
        assert_eq!(
            names(&fresh, cache.cached_slice(result)),
            ["leaf2", "mid", "base"]
        );
        assert_eq!(cache.stats().hits, 1);
        assert_eq!(cache.stats().frames_from_cache, 2);
    }

    #[test]
    fn leading_synthetic_full_hits_share_the_cached_tail() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let stored = walk(
            &[frame("<GC>"), frame("leaf"), frame("caller")],
            &[FrameAddr::NULL, addr(0x1000), addr(0x2000)],
            &[FrameAddr::NULL, addr(0x2000), addr(SHIM)],
        );
        let _ = cache.commit(
            ts,
            7,
            Plan::Walk {
                cause: MissCause::NoSlot,
            },
            &stored,
        );

        let fresh = walk(
            &[frame("<GC>"), frame("leaf fresh")],
            &[FrameAddr::NULL, addr(0x1000)],
            &[FrameAddr::NULL, addr(0x2000)],
        );
        let first = cache.commit(ts, 7, cache.classify(ts, anchor(0x1000, 7)), &fresh);
        let first_snapshot = cache.shared_chain(first).expect("full hit shares its tail");
        let second = cache.commit(ts, 7, cache.classify(ts, anchor(0x1000, 7)), &fresh);
        let second_snapshot = cache.shared_chain(second).expect("snapshot stays valid");

        assert!(Rc::ptr_eq(&first_snapshot, &second_snapshot));
        assert_eq!(second.cached_start(), 2);
        assert_eq!(cache.cached_slice(second)[0].func_name.as_ref(), "caller");
        assert_eq!(cache.stats().hits, 2);
        assert_eq!(cache.stats().partial_hits, 0);
    }

    #[test]
    fn deepest_frame_parent_is_the_shim_not_null() {
        // A thread idling at module level: the matched frame's raw previous
        // is the interpreter entry shim. The cross-check must expect the
        // SHIM address (what the walker will re-read), never NULL.
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let _ = store_walk(&mut cache, ts, 0, &[("<module>", 0x1000, SHIM)]);

        let plan = cache.classify(ts, anchor(0x1000, 0));
        assert_eq!(
            plan,
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 0
            })
        );
        let Plan::Reuse(reuse) = plan else {
            panic!("expected a reuse plan, got {plan:?}");
        };
        assert_eq!(cache.reuse_parent_addr(reuse), addr(SHIM));
    }

    #[test]
    fn bookmark_on_an_entry_shim_is_not_a_cache_match() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let frames = vec![frame("leaf"), frame("caller"), frame("base")];
        let output = walk(
            &frames,
            &[addr(0x1000), addr(0x2000), addr(0x3000)],
            &[addr(0x50), addr(0x3000), FrameAddr::NULL],
        );
        let _ = cache.commit(
            ts,
            7,
            Plan::Walk {
                cause: MissCause::NoSlot,
            },
            &output,
        );

        assert_eq!(
            cache.classify(ts, anchor(0x50, 8)),
            Plan::Walk {
                cause: MissCause::SeqMoved
            }
        );
    }

    #[test]
    fn cached_depth_preserves_skipped_frames() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let fresh = WalkOutput {
            frames: vec![frame("leaf"), frame("synthetic"), frame("base")],
            links: WalkLinks::Tracked(FrameLinks {
                addrs: vec![addr(0x1000), FrameAddr::NULL, addr(0x2000)],
                parents: vec![addr(0x2000), FrameAddr::NULL, addr(SHIM)],
                // Two skipped frames occurred between leaf and base; one more
                // interpreter-owned frame terminated the chain.
                depths: vec![1, 3, 4],
            }),
            walked_frames: 5,
        };
        let _ = cache.commit(
            ts,
            0,
            Plan::Walk {
                cause: MissCause::NoSlot,
            },
            &fresh,
        );

        let Plan::Reuse(reuse) = cache.classify(ts, anchor(0x1000, 0)) else {
            panic!("expected reuse plan");
        };
        assert_eq!(cache.reuse_walk_frame_count(reuse), 4);
    }

    #[test]
    fn partial_hit_requires_seq_advance_of_real_pops() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let _ = store_walk(
            &mut cache,
            ts,
            7,
            &[
                ("leaf", 0x1000, 0x2000),
                ("mid", 0x2000, 0x3000),
                ("base", 0x3000, SHIM),
            ],
        );

        // Bookmark moved to "mid" (index 1) => one real pop => seq 8.
        assert_eq!(
            cache.classify(ts, anchor(0x2000, 8)),
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 1
            })
        );
        // Same match with an unmoved seq is a recycled address, not a pop.
        assert_eq!(
            cache.classify(ts, anchor(0x2000, 7)),
            Plan::Walk {
                cause: MissCause::SeqMoved
            }
        );
    }

    #[test]
    fn pending_entry_blocks_lookup_across_group_boundary() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let mut frames = vec![frame("leaf"), frame("mid"), frame("base")];
        frames[0].entry_frame = EntryFrameState::complete(addr(0x1800));
        frames[1].entry_frame = EntryFrameState::PENDING;
        let output = walk(
            &frames,
            &[addr(0x1000), addr(0x2000), addr(0x3000)],
            &[addr(0x2000), addr(0x3000), addr(SHIM)],
        );
        assert!(
            cache
                .commit(
                    ts,
                    7,
                    Plan::Walk {
                        cause: MissCause::NoSlot,
                    },
                    &output,
                )
                .stored
        );

        let Plan::Reuse(reuse) = cache.classify(ts, anchor(0x2000, 8)) else {
            panic!("expected partial reuse");
        };
        assert_eq!(cache.reuse_entry_addr(reuse), None);
    }

    #[test]
    fn reuse_finds_completed_entry_within_group() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let mut frames = vec![frame("leaf"), frame("mid"), frame("base")];
        frames[0].entry_frame = EntryFrameState::complete(addr(0x1800));
        let output = walk(
            &frames,
            &[addr(0x1000), addr(0x2000), addr(0x3000)],
            &[addr(0x2000), addr(0x3000), addr(SHIM)],
        );
        assert!(
            cache
                .commit(
                    ts,
                    7,
                    Plan::Walk {
                        cause: MissCause::NoSlot,
                    },
                    &output,
                )
                .stored
        );

        let Plan::Reuse(reuse) = cache.classify(ts, anchor(0x2000, 8)) else {
            panic!("expected partial reuse");
        };
        assert_eq!(cache.reuse_entry_addr(reuse), Some(addr(0x1800)));
    }

    #[test]
    fn seq_comparison_wraps_like_uintptr() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let _ = store_walk(
            &mut cache,
            ts,
            usize::MAX,
            &[("leaf", 0x1000, 0x2000), ("mid", 0x2000, SHIM)],
        );
        // One real pop from usize::MAX wraps to 0.
        assert_eq!(
            cache.classify(ts, anchor(0x2000, 0)),
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 1
            })
        );
    }

    #[test]
    fn synthetic_null_addrs_do_not_count_as_pops() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let _ = store_walk(
            &mut cache,
            ts,
            7,
            &[
                ("leaf", 0x1000, 0x2000),
                ("<GC>", 0, 0),
                ("mid", 0x2000, 0x3000),
                ("base", 0x3000, SHIM),
            ],
        );
        // Match at index 2 with one REAL frame (leaf) below it => seq 8.
        assert_eq!(
            cache.classify(ts, anchor(0x2000, 8)),
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 2
            })
        );
    }

    #[test]
    fn grow_at_leaf_partial_reuses_via_match_at_zero() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let _ = store_walk(
            &mut cache,
            ts,
            3,
            &[("mid", 0x2000, 0x3000), ("base", 0x3000, SHIM)],
        );

        // Thread called deeper: bookmark still at "mid" (slot index 0), new
        // frames above it. classify must NOT demand top == anchor.frame.
        let plan = cache.classify(ts, anchor(0x2000, 3));
        assert_eq!(
            plan,
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 0
            })
        );
        let fresh = [frame("new_leaf"), frame("mid2")];
        let result = cache.commit(
            ts,
            3,
            plan,
            &walk(
                &fresh,
                &[addr(0x1500), addr(0x2000)],
                &[addr(0x2000), addr(0x3000)],
            ),
        );
        assert_eq!(
            names(&fresh, cache.cached_slice(result)),
            ["new_leaf", "mid2", "base"]
        );
        assert_eq!(cache.stats().hits, 1);
    }

    #[test]
    fn interior_partial_commit_splices_with_tail_shift() {
        let mut cache = FrameCache::default();
        let ts = tstate(0x10);
        let _ = store_walk(
            &mut cache,
            ts,
            7,
            &[
                ("leaf", 0x1000, 0x2000),
                ("mid", 0x2000, 0x3000),
                ("base", 0x3000, SHIM),
            ],
        );

        // Bookmark popped to "mid" (seq 8); thread then called two new frames.
        let plan = cache.classify(ts, anchor(0x2000, 8));
        assert_eq!(
            plan,
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 1
            })
        );
        let fresh = [frame("n1"), frame("n2"), frame("mid2")];
        let result = cache.commit(
            ts,
            8,
            plan,
            &walk(
                &fresh,
                &[addr(0x500), addr(0x600), addr(0x2000)],
                &[addr(0x600), addr(0x2000), addr(0x3000)],
            ),
        );
        assert!(result.stored);
        assert_eq!(
            names(&fresh, cache.cached_slice(result)),
            ["n1", "n2", "mid2", "base"]
        );
        assert_eq!(cache.stats().partial_hits, 1);
        // The slot now classifies against the spliced content.
        assert_eq!(
            cache.classify(ts, anchor(0x500, 8)),
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 0
            })
        );
    }

    #[test]
    fn refused_overflow_store_leaves_slot_untouched() {
        let mut cache = FrameCache::new(config(4, 3));
        let ts = tstate(0x10);
        let _ = store_walk(
            &mut cache,
            ts,
            7,
            &[
                ("leaf", 0x1000, 0x2000),
                ("mid", 0x2000, 0x3000),
                ("base", 0x3000, SHIM),
            ],
        );

        let plan = cache.classify(ts, anchor(0x1000, 7));
        // Fresh segment of 2 + tail of 2 exceeds capacity 3.
        let fresh = [frame("a"), frame("b")];
        let result = cache.commit(
            ts,
            7,
            plan,
            &walk(
                &fresh,
                &[addr(0x500), addr(0x1000)],
                &[addr(0x1000), addr(0x2000)],
            ),
        );
        assert!(!result.stored);
        assert_eq!(cache.stats().overflows, 1);

        // Output still complete: scratch + original tail.
        assert_eq!(
            names(&fresh, cache.cached_slice(result)),
            ["a", "b", "mid", "base"]
        );

        // Slot untouched: the old pair still classifies.
        assert_eq!(
            cache.classify(ts, anchor(0x1000, 7)),
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 0
            })
        );
    }

    #[test]
    fn walk_commit_refuses_chains_beyond_capacity() {
        let mut cache = FrameCache::new(config(4, 2));
        let refused = store_walk(
            &mut cache,
            tstate(0x10),
            0,
            &[
                ("a", 0x1000, 0x2000),
                ("b", 0x2000, 0x3000),
                ("c", 0x3000, SHIM),
            ],
        );
        assert!(!refused.stored);
        assert_eq!(cache.stats().overflows, 1);
        assert_eq!(
            cache.classify(tstate(0x10), anchor(0x1000, 0)),
            Plan::Walk {
                cause: MissCause::NoSlot
            }
        );
    }

    #[test]
    fn eviction_is_pressure_only_and_never_recent() {
        let mut cache = FrameCache::new(config(2, 16));
        cache.begin_sweep();
        let _ = store_walk(&mut cache, tstate(0x10), 0, &[("a", 0x1000, SHIM)]);
        let _ = store_walk(&mut cache, tstate(0x20), 0, &[("b", 0x2000, SHIM)]);

        // Both victims are too recent for the third thread in this epoch.
        let refused = store_walk(&mut cache, tstate(0x30), 0, &[("c", 0x3000, SHIM)]);
        assert!(!refused.stored);
        assert_eq!(cache.stats().evict_refused, 1);
        assert_eq!(
            cache.classify(tstate(0x10), anchor(0x1000, 0)),
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 0,
            })
        );

        // Two epochs later the min-epoch slot is evictable.
        cache.begin_sweep();
        cache.begin_sweep();
        let stored = store_walk(&mut cache, tstate(0x30), 0, &[("c", 0x3000, SHIM)]);
        assert!(stored.stored);
        assert_eq!(cache.stats().evictions, 1);
    }

    #[test]
    fn evicted_thread_full_hits_after_restore() {
        let mut cache = FrameCache::new(config(1, 16));
        cache.begin_sweep();
        let _ = store_walk(&mut cache, tstate(0x10), 5, &[("a", 0x1000, SHIM)]);
        cache.begin_sweep();
        cache.begin_sweep();
        // Pressure evicts thread 0x10's slot.
        let _ = store_walk(&mut cache, tstate(0x20), 0, &[("b", 0x2000, SHIM)]);
        assert_eq!(
            cache.classify(tstate(0x10), anchor(0x1000, 5)),
            Plan::Walk {
                cause: MissCause::NoSlot
            }
        );
        // Thread 0x10 re-stores (its remote seq is unchanged) and hits again.
        cache.begin_sweep();
        cache.begin_sweep();
        let _ = store_walk(&mut cache, tstate(0x10), 5, &[("a", 0x1000, SHIM)]);
        assert_eq!(
            cache.classify(tstate(0x10), anchor(0x1000, 5)),
            Plan::Reuse(ReusePlan {
                slot: 0,
                match_idx: 0
            })
        );
    }

    #[test]
    fn slots_are_keyed_by_tstate_and_skip_synthetic_tops() {
        let mut cache = FrameCache::default();
        let _ = store_walk(
            &mut cache,
            tstate(0x10),
            0,
            &[("<GC>", 0, 0), ("a", 0x1000, SHIM)],
        );
        let _ = store_walk(&mut cache, tstate(0x20), 0, &[("b", 0x2000, SHIM)]);

        // predicted_top_frame skips the leading NULL synthetic address.
        assert_eq!(cache.predicted_top_frame(tstate(0x10)), Some(addr(0x1000)));
        assert_eq!(cache.predicted_top_frame(tstate(0x20)), Some(addr(0x2000)));
        assert_eq!(cache.predicted_top_frame(tstate(0x30)), None);
    }
}

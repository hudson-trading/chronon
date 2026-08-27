//! Frame-cache lookup, continuation, and publication.

use super::chain::{FrameChainTermination, FrameWalker, WalkStart};
use super::CachedWalk;
use crate::cache::{FrameCache, FrameCacheAnchor, MissCause, Plan, ReusePlan};
use crate::python::stack::anchor::{clear_anchor, read_anchor_and_top, write_anchor, AnchorSite};
use crate::types::frame::EntryFrameState;
use crate::types::frame::FrameList;
use crate::{IncompleteFrameWalkReason, ProcessMemory, Result};
use chronon_process::capture::ThreadCapture;
use chronon_process::debug_log;
use chronon_python_engine::FrameAddr;

enum PublicationProof {
    NeedsGate,
    Verified,
}

impl<'a, P: ProcessMemory, C: ThreadCapture, S> FrameWalker<'a, P, C, S> {
    fn cache(&mut self) -> &mut FrameCache {
        self.unwinder
            .frame_cache_mut()
            .expect("the frame cache stays enabled during a cached walk")
    }

    fn invalidate_bookmark(&mut self, site: AnchorSite) {
        if !clear_anchor(&self.unwinder.core.handle, site) {
            self.unwinder.disable_frame_cache();
        }
    }

    fn adopt(&mut self, plan: Plan) -> Plan {
        if let Plan::Walk { .. } = plan {
            self.ctx.cache = None;
        }
        plan
    }

    fn reread_anchor_and_top(&mut self, site: AnchorSite) -> Option<(FrameCacheAnchor, FrameAddr)> {
        match read_anchor_and_top(
            &self.unwinder.core.handle,
            site,
            self.unwinder.core.debug_offsets.thread_state.current_frame,
        ) {
            Ok(read) => {
                self.unwinder
                    .core
                    .record_memory_reads(read.read_count, read.bytes_read);
                Some((read.anchor, read.top))
            }
            Err(error) => {
                tracing::debug!(
                    error = %error,
                    tstate = format_args!("0x{:x}", self.owner_tstate.as_usize()),
                    "failed to re-read frame-cache anchor and top"
                );
                None
            }
        }
    }

    fn snapshot_chunks_if_needed(&mut self) {
        if self.chunks.is_empty() {
            match super::chunks::copy_stack_chunks(self.unwinder, self.owner_tstate) {
                Ok(chunks) => self.chunks = chunks,
                Err(error) => {
                    tracing::debug!(
                        error = %error,
                        "failed to snapshot stack chunks; falling back to live frame reads"
                    );
                }
            }
        }
    }

    fn seal_chunk_epoch(
        &mut self,
        site: AnchorSite,
        expected: FrameCacheAnchor,
        top: FrameAddr,
    ) -> std::result::Result<(), MissCause> {
        debug_assert!(self.chunks.is_empty());
        self.snapshot_chunks_if_needed();
        match self.reread_anchor_and_top(site) {
            Some((now, top_now)) if now == expected && top_now == top => Ok(()),
            Some(_) => Err(MissCause::TopMoved),
            None => Err(MissCause::Unproven),
        }
    }

    fn cached_group_entry(
        &mut self,
        reuse: ReusePlan,
    ) -> std::result::Result<Option<FrameAddr>, MissCause> {
        match self.current_group_start {
            Some(_) => self
                .cache()
                .reuse_entry_addr(reuse)
                .map(Some)
                .ok_or(MissCause::StopNotReached),
            None => Ok(None),
        }
    }

    fn apply_cached_group_entry(&mut self, entry: Option<FrameAddr>) {
        if let (Some(group_start), Some(address)) = (self.current_group_start, entry) {
            self.out.frames[group_start].entry_frame = EntryFrameState::complete(address);
            self.current_group_start = None;
        }
    }

    fn gate_reuse(
        &mut self,
        reuse: ReusePlan,
        walk_resume: FrameAddr,
        expected: FrameCacheAnchor,
        site: AnchorSite,
        prevalidated: bool,
    ) -> std::result::Result<(), MissCause> {
        if self.cache().reuse_parent_addr(reuse) != walk_resume {
            return Err(MissCause::StopParentMismatch);
        }
        let entry = self.cached_group_entry(reuse)?;
        let observed_top = if prevalidated {
            expected.frame
        } else {
            match self.reread_anchor_and_top(site) {
                Some((now, top_now)) if now == expected => top_now,
                Some(_) => return Err(MissCause::AnchorRaced),
                None => return Err(MissCause::Unproven),
            }
        };
        if observed_top != expected.frame {
            return Err(MissCause::TopMoved);
        }
        self.apply_cached_group_entry(entry);
        Ok(())
    }

    fn resume_walk(&mut self, resume: FrameAddr) -> Result<FrameChainTermination> {
        if resume.is_null() {
            self.flush_imports();
            return Ok(FrameChainTermination::FullyWalked);
        }
        self.snapshot_chunks_if_needed();
        self.ctx.initial_frame = resume;
        self.ctx.cache = None;
        self.walk_chain(WalkStart::ContinueCurrentGroup)
    }

    pub(in crate::python::stack) fn collect_cached(
        mut self,
        cached: CachedWalk,
    ) -> Result<(FrameList, Option<IncompleteFrameWalkReason>)> {
        let site = AnchorSite {
            tstate: self.owner_tstate,
            offsets: cached.offsets,
            tid: self.ctx.thread_id,
        };
        match self.run_cached(site, cached.anchor) {
            Ok(frames) => Ok(frames),
            Err(error) => {
                self.invalidate_bookmark(site);
                Err(error)
            }
        }
    }

    fn run_cached(
        &mut self,
        site: AnchorSite,
        anchor: FrameCacheAnchor,
    ) -> Result<(FrameList, Option<IncompleteFrameWalkReason>)> {
        let tstate = self.owner_tstate;
        let top = self.ctx.initial_frame;
        let expected_at = |top: FrameAddr| FrameCacheAnchor {
            frame: top,
            sequence: anchor.sequence,
        };

        let plan = self.cache().classify(tstate, anchor);
        let mut plan = self.adopt(plan);
        let bookmark_changed = top != anchor.frame;
        let bookmark_was_written =
            bookmark_changed && write_anchor(&self.unwinder.core.handle, site, top);
        let bookmark_armed = !bookmark_changed || bookmark_was_written;
        let mut bookmark_must_clear = bookmark_was_written;
        if !bookmark_armed {
            plan = self.adopt(Plan::Walk {
                cause: MissCause::Unproven,
            });
        }
        debug_log!(
            "Cached collect plan",
            "FrameWalker::collect_cached: top=0x{:x}, anchor=0x{:x}, plan={:?}",
            top.as_usize(),
            anchor.frame.as_usize(),
            plan
        );

        let top_only_walk = matches!(plan, Plan::Reuse(_)) && top == anchor.frame;
        let prevalidated = top_only_walk
            && self
                .top_frame_snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.addr == top);
        let mut proof = Ok(PublicationProof::NeedsGate);
        if !top_only_walk {
            self.top_frame_snapshot = None;
            proof = if bookmark_armed {
                self.seal_chunk_epoch(site, expected_at(top), top)
                    .map(|()| PublicationProof::NeedsGate)
            } else {
                Err(MissCause::Unproven)
            };
            if let Err(cause) = proof {
                plan = self.adopt(Plan::Walk { cause });
            }
        }

        let mut termination = self.walk_chain(WalkStart::Fresh)?;
        if let Plan::Reuse(reuse) = plan {
            match termination {
                FrameChainTermination::StoppedAtCachedFrame { walk_resume_addr } => {
                    match self.gate_reuse(
                        reuse,
                        walk_resume_addr,
                        expected_at(top),
                        site,
                        prevalidated,
                    ) {
                        Ok(()) => {
                            let cached_frames = self.cache().reuse_walk_frame_count(reuse);
                            self.ensure_frame_limit(cached_frames)?;
                            proof = Ok(PublicationProof::Verified);
                        }
                        Err(cause) => {
                            proof = Err(cause);
                            bookmark_must_clear = true;
                            plan = self.adopt(Plan::Walk { cause });
                            termination = self.resume_walk(walk_resume_addr)?;
                        }
                    }
                }
                _ => {
                    plan = self.adopt(Plan::Walk {
                        cause: MissCause::StopNotReached,
                    });
                }
            }
        }

        let mut miss = match plan {
            Plan::Walk { cause } => Some(cause),
            Plan::Reuse(_) => None,
        };
        let mut storable = false;
        if !termination.is_incomplete() {
            let verdict = proof.and_then(|proof| match proof {
                PublicationProof::Verified => Ok(()),
                PublicationProof::NeedsGate => match self.reread_anchor_and_top(site) {
                    Some(pair) if pair == (expected_at(top), top) => Ok(()),
                    Some(_) => Err(MissCause::TopMoved),
                    None => Err(MissCause::Unproven),
                },
            });
            match verdict {
                Ok(()) => storable = true,
                Err(cause) => {
                    miss = Some(cause);
                    if let FrameChainTermination::StoppedAtCachedFrame { walk_resume_addr } =
                        termination
                    {
                        termination = self.resume_walk(walk_resume_addr)?;
                    }
                }
            }
        }
        if termination.is_incomplete() {
            miss = Some(MissCause::WalkIncomplete);
        }
        if let Some(cause) = miss {
            self.cache().record_walk(cause);
        }

        let mut stored = false;
        let (output, incomplete_reason) =
            if let FrameChainTermination::IncompleteWalk {
                expected_base, got, ..
            } = termination
            {
                debug_log!(
                    "Incomplete walk rejected",
                    "FrameWalker::collect_cached: incomplete walk rejected"
                );
                (
                    FrameList::default(),
                    Some(IncompleteFrameWalkReason {
                        expected_base: expected_base.as_usize(),
                        actual: got.as_usize(),
                    }),
                )
            } else if !storable {
                (FrameList::owned(std::mem::take(&mut self.out.frames)), None)
            } else {
                let cache = self
                    .unwinder
                    .frame_cache_mut()
                    .expect("the frame cache stays enabled during a cached walk");
                let result = cache.commit(tstate, anchor.sequence, plan, &self.out);
                stored = result.stored;
                let mut frames = std::mem::take(&mut self.out.frames);
                let frames = match cache.shared_chain(result) {
                    Some(chain) => FrameList::chain(frames, chain, result.cached_start()),
                    None => {
                        frames.extend_from_slice(cache.cached_slice(result));
                        FrameList::owned(frames)
                    }
                };
                (frames, None)
            };
        if !stored && bookmark_must_clear {
            self.invalidate_bookmark(site);
        }
        Ok((output, incomplete_reason))
    }
}

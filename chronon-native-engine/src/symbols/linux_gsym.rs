//! Linux GSYM sidecar discovery and symbolization.

use super::linux_backend::build_id_relative_path;
use super::linux_gsym_cache::BuildRequestOutcome;
use super::{
    build_native_symbol, with_path_suffix, ImageKey, ResolvedImage, SymbolizerWrapper,
    SymbolsBuilder, SymbolsRc,
};
use crate::linux::MappingBacking;
use crate::types::NativeSymbolPath;
use crate::{ModuleImageBase, SourceLocation};
use gsym::{FrameLookupOptions, LookupFrame, MappedGsym};
use gsym_cache::BuildId;
use rustc_hash::FxHashMap as HashMap;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct BorrowedString(usize);

impl BorrowedString {
    fn new(bytes: &[u8]) -> Self {
        Self(bytes.as_ptr() as usize)
    }
}

/// Strings in a mapped GSYM file have stable addresses for the life of the
/// mapping. Pointer keys let us intern names and source paths without
/// copying their bytes into the hash table.
#[derive(Default)]
struct GsymFrameCache {
    names: HashMap<BorrowedString, Rc<str>>,
    paths: HashMap<(BorrowedString, BorrowedString), Rc<NativeSymbolPath>>,
}

pub(super) struct GsymMap {
    reader: MappedGsym,
    frames: RefCell<GsymFrameCache>,
    usable: Cell<bool>,
}

impl GsymMap {
    fn new(reader: MappedGsym) -> Self {
        Self {
            reader,
            frames: RefCell::default(),
            usable: Cell::new(true),
        }
    }

    pub(super) fn is_usable(&self) -> bool {
        self.usable.get()
    }

    pub(super) fn invalidate(&self) {
        self.usable.set(false);
        *self.frames.borrow_mut() = GsymFrameCache::default();
    }
}

impl GsymFrameCache {
    fn intern_name(&mut self, name: &[u8]) -> Rc<str> {
        Rc::clone(
            self.names
                .entry(BorrowedString::new(name))
                .or_insert_with(|| {
                    let name = String::from_utf8_lossy(name);
                    wholesym::samply_symbols::demangle_any(name.as_ref()).into()
                }),
        )
    }

    fn intern_path(&mut self, frame: LookupFrame<'_>) -> Option<Rc<NativeSymbolPath>> {
        if frame.directory.is_empty() && frame.basename.is_empty() {
            return None;
        }
        let key = (
            BorrowedString::new(frame.directory),
            BorrowedString::new(frame.basename),
        );
        Some(Rc::clone(self.paths.entry(key).or_insert_with(|| {
            let needs_separator = !frame.directory.is_empty()
                && !frame.basename.is_empty()
                && !frame.directory.ends_with(b"/");
            let mut path = String::with_capacity(
                frame.directory.len() + usize::from(needs_separator) + frame.basename.len(),
            );
            path.push_str(&String::from_utf8_lossy(frame.directory));
            if needs_separator {
                path.push('/');
            }
            path.push_str(&String::from_utf8_lossy(frame.basename));
            NativeSymbolPath::shared(Rc::<str>::from(path))
        })))
    }
}

fn visit_gsym_candidate_paths(
    image: &Path,
    build_id: Option<&[u8]>,
    debug_dirs: &[PathBuf],
    mut visit: impl FnMut(&Path) -> bool,
) {
    // gsymtool's bulk conversion convention appends `.gsym` to the complete
    // ELF filename, for example `libc.so.6.gsym`.
    let adjacent = with_path_suffix(image, ".gsym");
    if !visit(&adjacent) {
        return;
    }

    let sibling = image
        .parent()
        .zip(image.file_name())
        .map(|(parent, filename)| {
            parent
                .join(".debug")
                .join(with_path_suffix(Path::new(filename), ".gsym"))
        });
    if let Some(path) = sibling.as_deref() {
        if path != adjacent && !visit(path) {
            return;
        }
    }
    if debug_dirs.is_empty() {
        return;
    }

    let relative_image = image.strip_prefix("/").unwrap_or(image);
    let build_id_path = build_id.and_then(|build_id| {
        let encoded = wholesym::ElfBuildId::from_bytes(build_id).to_string();
        build_id_relative_path(&encoded, "gsym")
    });
    for (index, root) in debug_dirs.iter().enumerate() {
        if debug_dirs[..index].contains(root) {
            continue;
        }
        if let Some(path) = &build_id_path {
            let candidate = root.join(path);
            if candidate != adjacent
                && sibling.as_deref() != Some(candidate.as_path())
                && !visit(&candidate)
            {
                return;
            }
        }
        let candidate = with_path_suffix(&root.join(relative_image), ".gsym");
        if candidate != adjacent
            && sibling.as_deref() != Some(candidate.as_path())
            && !visit(&candidate)
        {
            return;
        }
    }
}

#[cfg(test)]
pub(super) fn gsym_candidate_paths(
    image: &Path,
    build_id: Option<&[u8]>,
    debug_dirs: &[PathBuf],
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    visit_gsym_candidate_paths(image, build_id, debug_dirs, |path| {
        candidates.push(path.to_path_buf());
        true
    });
    candidates
}

fn build_id_matches(gsym: &GsymMap, expected: Option<&[u8]>) -> bool {
    match (expected, gsym.reader.build_id()) {
        (Some(expected), actual) if !actual.is_empty() => actual == expected,
        _ => true,
    }
}

impl SymbolizerWrapper {
    pub(super) fn ensure_gsym_map_loaded(
        &mut self,
        path: &Path,
        image_base: Option<ModuleImageBase>,
        backing: MappingBacking,
    ) -> bool {
        if let Some(state) = self.image_states.get(path) {
            if let Some(map) = state.gsym_map.get() {
                if map.is_usable() {
                    return true;
                }
                self.image_state_mut(path).gsym_map.store_failure();
                return false;
            }
            if state.gsym_map.is_attempted() {
                return false;
            }
        }

        let expected_build_id = self.expected_build_id(path, image_base, backing);
        let cache_build_id = expected_build_id
            .as_deref()
            .and_then(|bytes| BuildId::new(bytes).ok());
        let state = self.image_state_mut(path);
        state.gsym_build_id = cache_build_id.clone();
        let started_at = Instant::now();
        let shared_symbol_maps = self.shared_symbol_maps.as_ref();
        let cache_session = self.gsym_cache.clone();
        let mut loaded_map = None;
        let mut loaded_from_generated_cache = false;

        visit_gsym_candidate_paths(
            path,
            expected_build_id.as_deref(),
            &self.local_debug_dirs,
            |candidate| {
                let Some(key) = ImageKey::for_path(candidate) else {
                    return true;
                };
                if let Some(map) = shared_symbol_maps.and_then(|maps| maps.take_cached_gsym(&key)) {
                    if build_id_matches(&map, expected_build_id.as_deref()) {
                        loaded_map = Some(map);
                        return false;
                    }
                    return true;
                }

                // SAFETY: symbol sidecars are treated like the other read-only
                // debug artifacts Chronon maps. They must not be rewritten or
                // truncated while a profiling session is using them.
                let loaded = unsafe { MappedGsym::map(candidate) };
                let map = match loaded {
                    Ok(map) => Rc::new(GsymMap::new(map)),
                    Err(error) => {
                        tracing::debug!(
                            target: "chronon::native::symbols",
                            module = %path.display(),
                            gsym = %candidate.display(),
                            error = %error,
                            "failed to load GSYM sidecar"
                        );
                        return true;
                    }
                };
                if !build_id_matches(&map, expected_build_id.as_deref()) {
                    tracing::debug!(
                        target: "chronon::native::symbols",
                        module = %path.display(),
                        gsym = %candidate.display(),
                        "ignored GSYM sidecar with a mismatched build ID"
                    );
                    return true;
                }

                if key.matches_path_metadata(candidate) {
                    if let Some(shared) = shared_symbol_maps {
                        shared.store_gsym(key, &map);
                    }
                }
                tracing::debug!(
                    target: "chronon::native::symbols",
                    module = %path.display(),
                    gsym = %candidate.display(),
                    elapsed_ms = started_at.elapsed().as_millis(),
                    "loaded GSYM sidecar"
                );
                loaded_map = Some(map);
                false
            },
        );

        if loaded_map.is_none() {
            if let (Some(session), Some(build_id)) = (&cache_session, &cache_build_id) {
                loaded_map =
                    shared_symbol_maps.and_then(|maps| maps.take_cached_gsym_by_build_id(build_id));
                loaded_from_generated_cache = loaded_map.is_some();
                if loaded_map.is_none() {
                    match session.cache().lookup(build_id) {
                        Ok(Some(entry)) => {
                            // SAFETY: the cache entry owns a read-only file descriptor,
                            // publication is immutable, and pruning cannot invalidate an
                            // existing mapping after unlinking the directory entry.
                            match unsafe { MappedGsym::map_file(entry.file()) } {
                                Ok(reader) => {
                                    let map = Rc::new(GsymMap::new(reader));
                                    if build_id_matches(&map, expected_build_id.as_deref()) {
                                        if let Some(shared) = shared_symbol_maps {
                                            shared.store_gsym_by_build_id(build_id.clone(), &map);
                                        }
                                        session.record_access(build_id);
                                        tracing::debug!(
                                            target: "chronon::native::symbols",
                                            module = %path.display(),
                                            elapsed_ms = started_at.elapsed().as_millis(),
                                            "loaded GSYM from the Chronon cache"
                                        );
                                        loaded_map = Some(map);
                                        loaded_from_generated_cache = true;
                                    } else {
                                        tracing::debug!(
                                            target: "chronon::native::symbols",
                                            module = %path.display(),
                                            build_id = %build_id,
                                            "ignored cached GSYM with a mismatched build ID"
                                        );
                                    }
                                }
                                Err(error) => {
                                    tracing::debug!(
                                        target: "chronon::native::symbols",
                                        module = %path.display(),
                                        build_id = %build_id,
                                        error = %error,
                                        "failed to map cached GSYM"
                                    );
                                }
                            }
                        }
                        Ok(None) => {}
                        Err(error) => {
                            tracing::debug!(
                                target: "chronon::native::symbols",
                                module = %path.display(),
                                build_id = %build_id,
                                error = %error,
                                "GSYM cache lookup failed"
                            );
                        }
                    }
                } else {
                    session.record_access(build_id);
                }
            }
        }

        let loaded = loaded_map.is_some();
        let state = self.image_state_mut(path);
        state.gsym_map.store_option(loaded_map);
        state.gsym_from_generated_cache = loaded_from_generated_cache;
        if !loaded {
            self.schedule_gsym_build(path, backing);
        }
        loaded
    }

    fn schedule_gsym_build(&mut self, path: &Path, backing: MappingBacking) {
        if backing != MappingBacking::Linked || self.gsym_cache.is_none() {
            return;
        }
        let Some(build_id) = self
            .image_states
            .get(path)
            .and_then(|state| state.gsym_build_id.clone())
        else {
            return;
        };
        self.gsym_paths_by_build_id
            .entry(build_id.clone())
            .or_default()
            .push(path.to_path_buf());
        self.pending_gsym_builds
            .push((path.to_path_buf(), build_id));
    }

    pub(super) fn request_pending_gsym_builds(&mut self) {
        if self.pending_gsym_builds.is_empty()
            || self
                .gsym_build_retry_at
                .is_some_and(|retry_at| Instant::now() < retry_at)
        {
            return;
        }
        let Some(session) = self.gsym_cache.take() else {
            self.pending_gsym_builds.clear();
            return;
        };
        let pending = std::mem::take(&mut self.pending_gsym_builds);
        let mut disconnected = false;
        for (path, build_id) in pending {
            match session.request_build(build_id.clone(), &path) {
                BuildRequestOutcome::Full => {
                    self.pending_gsym_builds.push((path, build_id));
                }
                BuildRequestOutcome::Disconnected => disconnected = true,
                BuildRequestOutcome::Queued
                | BuildRequestOutcome::Deferred
                | BuildRequestOutcome::AlreadyPending => {}
            }
        }
        if disconnected {
            self.pending_gsym_builds.clear();
            self.gsym_paths_by_build_id.clear();
            self.gsym_build_retry_at = None;
        } else {
            if self.pending_gsym_builds.is_empty() {
                self.gsym_build_retry_at = None;
            } else {
                self.gsym_build_retry_at = Some(Instant::now() + Duration::from_secs(1));
            }
            self.gsym_cache = Some(session);
        }
    }

    pub(super) fn symbolize_with_gsym(&mut self, image: &ResolvedImage) -> Option<SymbolsRc> {
        if !self.ensure_gsym_map_loaded(&image.path, Some(image.image_base), image.backing) {
            return None;
        }
        let map = Rc::clone(self.image_states.get(image.path.as_ref())?.gsym_map.get()?);
        let options = FrameLookupOptions {
            line_information: true,
            inline_frames: self.include_inlines,
        };
        let scratch = &mut self.gsym_scratch;
        let mut frame_cache = map.frames.borrow_mut();
        let mut symbols = SymbolsBuilder::default();
        let found = map
            .reader
            .for_each_frame(image.svma, options, scratch, |frame| {
                let name = frame_cache.intern_name(frame.name);
                let source = SourceLocation {
                    file: frame_cache.intern_path(frame),
                    line: (frame.line != 0).then_some(frame.line),
                    ..SourceLocation::default()
                };
                symbols.push(build_native_symbol(
                    name,
                    source,
                    &image.module_name,
                    image.module_offset,
                    image.is_python_runtime,
                ));
            });
        drop(frame_cache);
        match found {
            Ok(_) => Some(symbols.finish()),
            Err(error) => {
                map.invalidate();
                let state = self.image_state_mut(image.path.as_ref());
                let rebuild = state.gsym_from_generated_cache;
                state.gsym_map.store_failure();
                if rebuild {
                    self.schedule_gsym_build(&image.path, image.backing);
                }
                tracing::debug!(
                    target: "chronon::native::symbols",
                    module = %image.path.display(),
                    address = image.svma,
                    error = %error,
                    "GSYM lookup failed"
                );
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_paths_cover_adjacent_and_debug_roots() {
        let paths = gsym_candidate_paths(
            Path::new("/usr/bin/app"),
            Some(&[0x12, 0x34, 0xab]),
            &[PathBuf::from("/symbols")],
        );
        assert_eq!(
            paths,
            [
                PathBuf::from("/usr/bin/app.gsym"),
                PathBuf::from("/usr/bin/.debug/app.gsym"),
                PathBuf::from("/symbols/.build-id/12/34ab.gsym"),
                PathBuf::from("/symbols/usr/bin/app.gsym"),
            ]
        );
    }

    #[test]
    fn suffix_is_appended_instead_of_replacing_an_extension() {
        assert_eq!(
            with_path_suffix(Path::new("libpython3.14.so.1.0"), ".gsym"),
            PathBuf::from("libpython3.14.so.1.0.gsym")
        );
        assert_eq!(
            with_path_suffix(Path::new("app"), ".gsym"),
            PathBuf::from("app.gsym")
        );
    }
}

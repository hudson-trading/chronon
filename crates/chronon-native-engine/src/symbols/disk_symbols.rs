//! On-disk symbol-map loading and Linux debug redirects.

use super::*;
use std::time::Instant;

#[cfg(target_os = "linux")]
impl SharedSymbolMaps {
    const MAX_RECENT_MAPS: usize = 4;
    const MAX_IMAGE_BYTES: u64 = 2 * 1024 * 1024;

    // Return the file change time for a possible load, revoking stale entries
    // before the weak lookup can bring them back into use.
    fn prepare_retention(
        &self,
        key: &ImageKey,
        path: &Path,
        dirs: &[PathBuf],
    ) -> Option<(i64, i64)> {
        let mut cache = self.0.borrow_mut();
        let SharedSymbolMapCache { maps, recent, .. } = &mut *cache;
        let recent = recent.as_mut()?;
        if key.size > Self::MAX_IMAGE_BYTES {
            return None;
        }
        let Some(weak) = maps.get(key).filter(|weak| weak.strong_count() != 0) else {
            return linux_backend::retention_stamp(path, dirs);
        };

        // Only an idle map needs another ELF check. At most one strong
        // reference belongs to this cache. Check before upgrading the weak one.
        if weak.strong_count() > 1 {
            return None;
        }
        let index = recent
            .iter()
            .position(|entry| Rc::as_ptr(&entry.map) == weak.as_ptr())?;
        let ctime = linux_backend::retention_stamp(path, dirs);
        if Some(recent[index].ctime) != ctime {
            recent.remove(index);
        }
        ctime
    }

    fn retain_map(&self, key: &ImageKey, map: &Rc<WholeSymbolMap>, ctime: (i64, i64)) {
        if let Some(recent) = &mut self.0.borrow_mut().recent {
            if recent.len() == Self::MAX_RECENT_MAPS {
                use std::hash::BuildHasher;
                // A FIFO misses on every load when children cycle through
                // five images in the same order. Vary the victim by image.
                let slot = rustc_hash::FxBuildHasher.hash_one(key) as usize % Self::MAX_RECENT_MAPS;
                recent.swap_remove(slot);
            }
            recent.push(RecentMap {
                map: Rc::clone(map),
                ctime,
            });
        }
    }
}

impl SymbolizerWrapper {
    pub(super) fn symbolize_with_wholesym(
        &mut self,
        image: &ResolvedImage,
        lookup_address: LookupAddress,
    ) -> Option<Vec<NativeSymbol>> {
        if !self.symbol_map_attempted(image.path) {
            let Some(image_path) = image.image_path() else {
                self.update_image_state(image.path, |state| state.symbol_map = LoadState::Failed);
                return None;
            };
            self.ensure_symbol_map_loaded(image.path, image_path, image.logical_path_allowed());
        }
        let symbol_map = Rc::clone(self.image_states.get(image.path)?.symbol_map.get()?);
        let addr_info = self.runtime.block_on(symbol_map.lookup(lookup_address))?;
        let include_inlines = self.include_inlines;
        let source_paths = &mut self.image_states.get_mut(image.path)?.source_paths;
        Some(build_native_symbols_from_wholesym(
            addr_info,
            &symbol_map,
            source_paths,
            image,
            include_inlines,
        ))
    }

    pub(super) fn ensure_symbol_map_loaded(
        &mut self,
        path: &Path,
        image_path: &Path,
        _allow_logical_path: bool,
    ) {
        // A load is attempted once per image state. Module invalidation creates
        // a fresh state and permits another attempt.
        if self.symbol_map_attempted(path) {
            return;
        }

        #[cfg(target_os = "linux")]
        let (load_path, cache_path) = {
            self.ensure_linux_debug_file(path, image_path, _allow_logical_path);
            // Build-ID-less debuglink files need the linked ELF as Wholesym's
            // entry point; direct loading retains names but loses DWARF lines.
            self.image_states
                .get(path)
                .and_then(|state| match state.debug_file.get() {
                    Some(LinuxDebugFile::BuildId(debug_file)) => {
                        Some((debug_file.clone(), debug_file.clone()))
                    }
                    Some(LinuxDebugFile::DebugLink) if _allow_logical_path => {
                        Some((path.to_path_buf(), path.to_path_buf()))
                    }
                    Some(LinuxDebugFile::DebugLink) | None => None,
                })
                .unwrap_or_else(|| (image_path.to_path_buf(), path.to_path_buf()))
        };
        #[cfg(target_os = "macos")]
        let (load_path, cache_path) = (image_path.to_path_buf(), path.to_path_buf());

        self.load_symbol_map_from_path_keyed(path, &load_path, &cache_path);
    }

    #[cfg(target_os = "linux")]
    pub(super) fn load_symbol_map_from_path(&mut self, path: &Path, load_path: &Path) {
        self.load_symbol_map_from_path_keyed(path, load_path, load_path);
    }

    /// Load symbols from an exact file while keeping the logical module key.
    fn load_symbol_map_from_path_keyed(
        &mut self,
        path: &Path,
        load_path: &Path,
        cache_path: &Path,
    ) {
        // The shared cache is weak and keyed by both the logical cache path and
        // the metadata of the file that Wholesym opens. Failures stay local.
        let shared = self
            .shared_symbol_maps
            .clone()
            .zip(ImageKey::for_paths(cache_path, load_path));

        #[cfg(target_os = "linux")]
        let stamp = shared
            .as_ref()
            .and_then(|(maps, key)| maps.prepare_retention(key, load_path, &self.local_debug_dirs));
        if let Some((maps, key)) = &shared {
            if let Some(cached) = maps.take_cached(key) {
                self.update_image_state(path, |state| {
                    state.symbol_map = LoadState::Loaded(cached);
                });
                return;
            }
        }

        let started_at = Instant::now();
        #[cfg(target_os = "macos")]
        let disambiguator = Some(MultiArchDisambiguator::BestMatchForNative);
        #[cfg(target_os = "linux")]
        let disambiguator = None;
        let runtime = Rc::clone(&self.runtime);
        let loaded = runtime.block_on(
            self.ensure_symbol_manager()
                .load_symbol_map_for_binary_at_path(load_path, disambiguator),
        );
        if let Err(err) = &loaded {
            tracing::debug!(target: "chronon::native::symbols",
                module = %path.display(),
                error = %err,
                "wholesym failed to load symbols for module"
            );
        }
        let succeeded = loaded.is_ok();
        // Wholesym can find a separate debug file while opening the image.
        #[cfg(target_os = "linux")]
        let retain = stamp.filter(|&before| {
            succeeded
                && linux_backend::retention_stamp(load_path, &self.local_debug_dirs) == Some(before)
        });
        self.update_image_state(path, |state| {
            state.symbol_map = loaded
                .map(Rc::new)
                .map_or(LoadState::Failed, LoadState::Loaded);
            if let Some((maps, key)) = shared {
                // Do not publish a map under stale metadata if the image was
                // replaced while wholesym was opening it.
                if key.matches_metadata(load_path) {
                    if let LoadState::Loaded(map) = &state.symbol_map {
                        #[cfg(target_os = "linux")]
                        if let Some(ctime) = retain {
                            maps.retain_map(&key, map, ctime);
                        }
                        maps.store(key, map);
                    }
                }
            }
        });
        tracing::debug!(
            target: "chronon::native::symbols",
            module = %path.display(),
            elapsed_ms = started_at.elapsed().as_millis(),
            loaded = succeeded,
            "native symbol map load completed"
        );
    }

    #[cfg(target_os = "linux")]
    fn ensure_linux_debug_file(
        &mut self,
        path: &Path,
        image_path: &Path,
        allow_logical_path: bool,
    ) {
        if self
            .image_states
            .get(path)
            .is_some_and(|state| state.debug_file.is_attempted())
        {
            return;
        }
        // Prefer a build-ID file. A debuglink is safe only when the logical
        // image path still names the mapped file.
        let debug_file = find_linux_debug_file(image_path, &self.local_debug_dirs)
            .map(LinuxDebugFile::BuildId)
            .or_else(|| {
                allow_logical_path.then_some(())?;
                gnu_debuglink_file(path, image_path).map(|debuglink| {
                    if debuglink.has_build_id {
                        LinuxDebugFile::BuildId(debuglink.path)
                    } else {
                        LinuxDebugFile::DebugLink
                    }
                })
            });
        self.update_image_state(path, |state| {
            state.debug_file.store_option(debug_file);
        });
    }
}

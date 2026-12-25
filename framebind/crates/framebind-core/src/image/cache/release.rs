//! How entries go: an eviction, the last handle's drop, the background's and the lock's
//! release, a lost surface, a failed upload, memory pressure and the cache's drop.

use framebind_render::backend::{PictureUpload, SlotSet, TextureSlot, TextureUpload};

use super::{ImageCache, ImageError, State, shown};

impl ImageCache {
    /// Drops entry `index` at a bound, counting the eviction.
    pub(super) fn evict(&mut self, index: u32) {
        self.stats.evictions += 1;
        self.drop_entry(index);
    }

    /// Drops entry `index` with its key and kept bytes: its job is cancelled, its texture
    /// released, its pixels wiped, and it leaves the cache's queues.
    pub(super) fn drop_entry(&mut self, index: u32) {
        self.stop_job(index);
        self.release_gpu(index);
        let Some(entry) = self.entries[index as usize].take() else {
            return;
        };
        self.live -= 1;
        self.free_bytes(entry.bytes());
        self.kept_bytes -= entry.kept_bytes();
        match entry.state {
            State::Queued => self.pending.retain(|&queued| queued != index),
            State::Decoded(_) => self.uploads_due.retain(|&due| due != index),
            _ => {}
        }
        // The key, the kept bytes and the pixels are wiped as they drop.
        drop(entry);
    }

    /// Cancels entry `index`'s running job, which then delivers a result that drops; a job
    /// waiting for the permit wakes and ends.
    fn stop_job(&mut self, index: u32) {
        let Some(entry) = self.entries[index as usize].as_mut() else {
            return;
        };
        if let State::Decoding { cancel, .. } = &entry.state {
            cancel.cancel();
            entry.state = State::Waiting;
            self.permit.wake_all();
        }
    }

    /// Takes entry `index` off the GPU, if it is on it, and leaves it lost: a create the host
    /// has not taken is taken back (wiped), with no release; otherwise a release is queued.
    /// True when a release was queued.
    fn release_gpu(&mut self, index: u32) -> bool {
        let Some(entry) = self.entries[index as usize].as_mut() else {
            return false;
        };
        let State::OnGpu(picture) = &entry.state else {
            return false;
        };
        let (slot, bytes) = (picture.slot, picture.bytes());
        entry.state = State::Lost;
        self.free_bytes(bytes);
        self.used.remove(slot);
        let waiting = self
            .uploads
            .iter()
            .rposition(|upload| is_create_of(upload, slot));
        match waiting {
            Some(at) => {
                drop(self.uploads.remove(at));
                false
            }
            None => {
                let release = PictureUpload::Release { slot };
                self.uploads.push(TextureUpload::Picture(release));
                true
            }
        }
    }

    /// Takes entry `index`'s pixels away and leaves it lost, its key and kept bytes kept.
    fn lose(&mut self, index: u32) {
        let Some(entry) = self.entries[index as usize].as_mut() else {
            return;
        };
        let bytes = entry.bytes();
        if let State::Decoded(_) = entry.state {
            self.uploads_due.retain(|&due| due != index);
        }
        entry.state = State::Lost;
        self.free_bytes(bytes);
    }

    /// Drops the entries no handle holds any more: the frame after the last one dropped.
    pub(super) fn drop_unheld(&mut self) {
        for index in 0..self.entries.len() {
            let Some(entry) = self.entries[index].as_mut() else {
                continue;
            };
            entry.holders.retain(|holder| holder.strong_count() > 0);
            if entry.holders.is_empty() {
                self.drop_entry(index as u32);
            }
        }
    }

    /// The background's and the lock's release: cancels every running job, drops the waiting
    /// ones and the results not yet taken (wiped), and takes every picture off the GPU. With
    /// `keep_encoded`, the entries drawn in the last two frames that hold kept bytes stay,
    /// lost, with their key and bytes; every other entry drops with its key. True when a
    /// release was queued, so the host's purge must carry it.
    pub(crate) fn release(&mut self, keep_encoded: bool) -> bool {
        let mut released = false;
        let frame = self.frame;
        for index in 0..self.entries.len() as u32 {
            let Some(entry) = self.entries[index as usize].as_ref() else {
                continue;
            };
            let keep = keep_encoded && entry.kept.is_some() && shown(entry, frame);
            self.stop_job(index);
            released |= self.release_gpu(index);
            if keep {
                self.lose(index);
                self.entry_mut(index).retried = false;
            } else {
                self.drop_entry(index);
            }
        }
        self.pending.clear();
        let mut late = std::mem::take(&mut self.spare);
        self.results.take(&mut late);
        // Results that came in before this call: their pixels and bytes are wiped here.
        late.clear();
        self.spare = late;
        released
    }

    /// A new surface: every picture on the GPU is lost with it and decodes again when drawn,
    /// from its kept bytes when it has some. The queued steps were for the old surface: they
    /// drop, wiped.
    pub(crate) fn lost(&mut self) {
        for index in 0..self.entries.len() as u32 {
            let on_gpu = self.entries[index as usize]
                .as_ref()
                .is_some_and(|entry| matches!(entry.state, State::OnGpu(_)));
            if on_gpu {
                self.lose(index);
                // Its upload worked on the old surface: a failure on the new one is a first.
                self.entry_mut(index).retried = false;
            }
        }
        self.used = SlotSet::new();
        self.uploads.clear();
    }

    /// The renderer refused the creates of `slots`: each picture is decoded and sent again
    /// once, then fails `OutOfMemory`. The renderer holds no failed slot, so none is released.
    /// A slot whose create the host has not taken yet is skipped: the report is about the
    /// slot's earlier picture, and the new create goes out as it is. A picture that leaves
    /// the GPU with a surface or the background's release after its retry gets a retry again.
    /// A failed slot asks for a frame, so the elements that draw its picture show it loading
    /// or failed, and a lost one decodes again with no other frame needed.
    pub(crate) fn failed(&mut self, slots: SlotSet) {
        for slot in slots.iter() {
            if self.uploads.iter().any(|upload| is_create_of(upload, slot)) {
                continue;
            }
            let holder = self.entries.iter().position(|entry| {
                entry.as_ref().is_some_and(
                    |entry| matches!(&entry.state, State::OnGpu(picture) if picture.slot == slot),
                )
            });
            let Some(index) = holder else {
                continue;
            };
            self.used.remove(slot);
            let index = index as u32;
            let retried = self.entry_mut(index).retried;
            self.lose(index);
            let entry = self.entry_mut(index);
            if retried {
                entry.state = State::Failed(ImageError::OutOfMemory);
            } else {
                entry.retried = true;
            }
            // Its elements show it lost or failed, and a lost one decodes again, at a frame.
            self.failed_since_frame = true;
        }
    }

    /// Memory pressure: evicts what the last frame did not draw and drops every kept byte.
    pub(crate) fn trim(&mut self) {
        let frame = self.frame;
        for index in 0..self.entries.len() as u32 {
            let undrawn = self.entries[index as usize]
                .as_ref()
                .is_some_and(|entry| entry.last_drawn != frame);
            if undrawn {
                self.evict(index);
            }
        }
        self.drop_kept();
    }

    /// Drops every kept byte, wiped.
    fn drop_kept(&mut self) {
        for entry in self.entries.iter_mut().flatten() {
            entry.kept = None;
        }
        self.kept_bytes = 0;
    }
}

impl Drop for ImageCache {
    /// Closes the result queue (a later result drops on its pool thread, wiped), cancels every
    /// running job, wakes a job waiting for the permit, and closes the pool, whose threads end
    /// after the job they run.
    fn drop(&mut self) {
        self.results.close();
        for entry in self.entries.iter().flatten() {
            if let State::Decoding { cancel, .. } = &entry.state {
                cancel.cancel();
            }
        }
        self.permit.wake_all();
        if let Some(pool) = self.pool.get() {
            pool.close();
        }
    }
}

/// Whether `upload` is a create of `slot`.
fn is_create_of(upload: &TextureUpload, slot: TextureSlot) -> bool {
    matches!(
        upload,
        TextureUpload::Picture(PictureUpload::Create { slot: s, .. }) if *s == slot
    )
}

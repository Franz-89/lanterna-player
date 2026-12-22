//! A slot that holds only the newest request, for worker threads that must not queue work the
//! person has moved past (seek previews, covers, recent rows).

/// One pending request, replaced by every newer one. A generation number lets the worker tell,
/// after a slow job, whether the world was reset (file changed, tooltip hidden) while it worked.
pub struct Latest<T> {
    pending: Option<(u64, T)>,
    generation: u64,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Latest {
            pending: None,
            generation: 0,
        }
    }
}

impl<T> Latest<T> {
    pub fn put(&mut self, request: T) {
        self.pending = Some((self.generation, request));
    }

    /// The pending request with the generation it was made in.
    pub fn take(&mut self) -> Option<(u64, T)> {
        self.pending.take()
    }

    /// Forgets the pending request and makes every job in flight obsolete.
    pub fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = None;
    }

    /// Nothing is waiting: a job that ended in an error was not superseded by a newer one.
    pub fn is_idle(&self) -> bool {
        self.pending.is_none()
    }

    /// The generation work that starts now belongs to.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_current(&self, generation: u64) -> bool {
        generation == self.generation
    }
}

#[cfg(test)]
mod tests;

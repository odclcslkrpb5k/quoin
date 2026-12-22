//! Between threads.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Takes a lock, also when a thread panicked while it had it: that thread's job is lost, and the rest
/// goes on. So nothing may be left half changed under a lock where a panic is possible.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

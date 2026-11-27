//! Debounced searches that drop stale results: every new query takes a
//! [`Ticket`] from the [`SearchVersion`]; results are only written while their
//! ticket is still current.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use freya::prelude::*;

/// Counter of the latest query. Not reactive: bumping it inside an effect
/// must not re-trigger the effect.
#[derive(Clone)]
pub struct SearchVersion(Arc<AtomicU64>);

/// The query a search was started for; stale once a newer one started.
#[derive(Clone)]
pub struct Ticket {
    version: Arc<AtomicU64>,
    id: u64,
}

impl SearchVersion {
    /// Starts a query: every earlier ticket goes stale.
    pub fn next(&self) -> Ticket {
        Ticket {
            version: self.0.clone(),
            id: self.0.fetch_add(1, Ordering::Relaxed) + 1,
        }
    }

    /// The ticket of the latest query (for follow-up requests such as "load
    /// more", dropped when a new query starts).
    pub fn current(&self) -> Ticket {
        Ticket {
            version: self.0.clone(),
            id: self.0.load(Ordering::Relaxed),
        }
    }
}

impl Ticket {
    pub fn is_current(&self) -> bool {
        self.version.load(Ordering::Relaxed) == self.id
    }

    /// Waits `delay`, then says whether this is still the latest query.
    pub async fn debounce(&self, delay: Duration) -> bool {
        timer(delay).await;
        self.is_current()
    }
}

pub fn use_search_version() -> SearchVersion {
    use_hook(|| SearchVersion(Arc::new(AtomicU64::new(0)))).clone()
}

/// Runs a search when `deps` change, `delay` after the last change.
///
/// `on_change` runs at once on each change (reset results, show a spinner);
/// returning `false` skips the search (an empty query). `search` then runs
/// after the debounce, only if no newer change came; it must check
/// [`Ticket::is_current`] before writing its results.
pub fn use_debounced_search<D, Fut>(
    deps: &D,
    delay: Duration,
    mut on_change: impl FnMut(&D) -> bool + 'static,
    search: impl Fn(D, Ticket) -> Fut + 'static,
) -> SearchVersion
where
    D: Clone + PartialEq + 'static,
    Fut: Future<Output = ()> + 'static,
{
    let version = use_search_version();
    let started = version.clone();
    use_side_effect_with_deps(deps, move |deps: &D| {
        let ticket = started.next();
        if !on_change(deps) {
            return;
        }
        let search = search(deps.clone(), ticket.clone());
        spawn(async move {
            if ticket.debounce(delay).await {
                search.await;
            }
        });
    });
    version
}

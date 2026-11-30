//! Results of the Bridge RPCs that change data and must not run twice.
//!
//! `gdrive_import`, `paper_import_local_pdf` and `agent_run_once` import a
//! file or start an Agent run. When the link drops before the result comes
//! back, the tablet cannot tell whether the call ran, and the user may retry.
//! The tablet sends the same `operationId` for that retry; the Host keeps each
//! successful result for `TTL` under `(Vault id, device id, operation id)` and
//! answers the retry with it instead of running the call again. The Vault is
//! part of the key, so after the desktop switches Vaults a retry runs in the
//! new one, even while the old Vault's call is still running. A retry that arrives
//! while the first call still runs waits for that call. Failures are not
//! kept, so a retry after a definite error runs again; a retry that was
//! waiting when the first call failed runs the call itself once, instead of
//! receiving the same error.
//!
//! A call that is still running is never expired or evicted: dropping its
//! slot would let a retry start a second run. `TTL` counts from when the
//! result was stored. Each device may have `PER_DEVICE` operations; at that
//! limit only its own oldest stored result makes room, so a device cannot
//! push out another device's results that way. Once `CAPACITY` entries are
//! kept in all, a new operation drops the oldest stored result of any device:
//! with more than `CAPACITY / PER_DEVICE` (four) devices busy at once, one can
//! push out another's results. Running calls are never dropped, so the total
//! can pass `CAPACITY`, up to `PER_DEVICE` per paired device.
//!
//! A call that fails, panics or is dropped stores nothing, and its entry goes
//! as soon as no retry waits on it: failures do not use up a device's limit.
//!
//! The same Vault id counts as the same Vault. Two local copies of one synced
//! Vault on this desktop share an id (sync adopts the remote one), so switching
//! between them keeps their results together. A Vault that first joins a remote
//! while the Bridge runs keeps its old id here until the Bridge restarts. Both
//! are rare, and the key stays as it is.
//!
//! This is not a general RPC idempotency table: only `DEDUPED_METHODS` take an
//! operation id, and calls without one run as before.

use crate::core::error::AppError;
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::OnceCell;

/// The RPCs whose retry must not import or run again.
const DEDUPED_METHODS: [&str; 3] = ["gdrive_import", "paper_import_local_pdf", "agent_run_once"];
/// How long a stored result is kept for a retry.
const TTL: Duration = Duration::from_secs(10 * 60);
/// Most operations one device may have at once; its oldest stored result
/// makes room for a new one.
const PER_DEVICE: usize = 64;
/// Entries kept across devices before a new operation drops the oldest stored
/// result of any device. Running calls are never dropped, so the total can
/// pass it (up to `PER_DEVICE` per device).
const CAPACITY: usize = 256;
const MAX_OPERATION_ID_LEN: usize = 128;

type Slot = Arc<OnceCell<Value>>;

/// One operation: the Vault it runs in, the device that sent it, and the id
/// the device gave it. The same id from another device, or in another Vault,
/// is another operation.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    vault: String,
    device: String,
    operation: String,
}

impl Key {
    fn new(vault_id: &str, device_id: &str, operation_id: &str) -> Self {
        Self {
            vault: vault_id.to_string(),
            device: device_id.to_string(),
            operation: operation_id.to_string(),
        }
    }
}

struct Entry {
    slot: Slot,
    /// When the result was stored; `None` while the call runs.
    stored_at: Option<Instant>,
}

impl Entry {
    /// A stored result older than `TTL` at `now`. A running call never expires.
    fn expired(&self, now: Instant) -> bool {
        self.stored_at
            .is_some_and(|at| now.saturating_duration_since(at) >= TTL)
    }
}

#[derive(Default)]
pub(super) struct OperationCache {
    entries: HashMap<Key, Entry>,
}

impl OperationCache {
    /// The slot for one operation, shared by the first call and its retries.
    fn slot(&mut self, key: &Key, now: Instant) -> Result<Slot, AppError> {
        // A result stored by a call whose `finish` has not run yet still
        // counts from now, so it cannot linger without a timestamp.
        for entry in self.entries.values_mut() {
            if entry.stored_at.is_none() && entry.slot.initialized() {
                entry.stored_at = Some(now);
            }
        }
        self.entries.retain(|_, entry| !entry.expired(now));
        if let Some(entry) = self.entries.get(key) {
            return Ok(Arc::clone(&entry.slot));
        }
        // A device's limit counts its operations in every Vault.
        let mine = self
            .entries
            .keys()
            .filter(|other| other.device == key.device)
            .count();
        if mine >= PER_DEVICE && !self.evict_oldest(Some(&key.device)) {
            return Err(AppError::domain(
                "bridge_operations_busy",
                "Too many operations from this device are still running; try again when one finishes",
            ));
        }
        if self.entries.len() >= CAPACITY {
            // Only stored results go; running calls are bounded per device.
            self.evict_oldest(None);
        }
        let slot = Slot::default();
        self.entries.insert(
            key.clone(),
            Entry {
                slot: Arc::clone(&slot),
                stored_at: None,
            },
        );
        Ok(slot)
    }

    /// Drop the oldest stored result, of `device_id` only when given. Running
    /// calls are never chosen. Returns whether one was dropped.
    fn evict_oldest(&mut self, device_id: Option<&str>) -> bool {
        let oldest = self
            .entries
            .iter()
            .filter(|(key, _)| device_id.is_none_or(|id| key.device == id))
            .filter_map(|(key, entry)| entry.stored_at.map(|at| (at, key)))
            .min_by_key(|(at, _)| *at)
            .map(|(_, key)| key.clone());
        oldest.is_some_and(|key| self.entries.remove(&key).is_some())
    }

    /// Drop the entry of a call that ended without storing a result (it
    /// failed, panicked or was dropped), unless a retry still waits on it:
    /// that retry runs the call itself and releases the entry in turn.
    fn release(&mut self, key: &Key, slot: &Slot) {
        let unused = self.entries.get(key).is_some_and(|entry| {
            // Only the map and the caller hold the slot. Clones are made under
            // this lock alone (`slot`), so the count cannot rise meanwhile.
            Arc::ptr_eq(&entry.slot, slot) && !slot.initialized() && Arc::strong_count(slot) == 2
        });
        if unused {
            self.entries.remove(key);
        }
    }

    /// Forget the results stored for `device_id` in every Vault, once it was
    /// removed: the same id from it runs again. Calls still running stay, so
    /// a retry does not run one a second time and their waiters still get
    /// the result.
    pub(super) fn forget_device_results(&mut self, device_id: &str) {
        self.entries
            .retain(|key, entry| key.device != device_id || entry.stored_at.is_none());
    }

    /// Start the `TTL` of the result just stored in `slot`.
    fn finish(&mut self, key: &Key, slot: &Slot, now: Instant) {
        if let Some(entry) = self.entries.get_mut(key) {
            if Arc::ptr_eq(&entry.slot, slot) && entry.stored_at.is_none() {
                entry.stored_at = Some(now);
            }
        }
    }
}

/// Test hook: a `Release` of this operation id waits on the barrier at the
/// very end of `drop`, after it let go of the lock and handled its slot. Two
/// releases of one operation then both finish `drop` before either's fields
/// are dropped, which is the moment a handle dropped outside the lock would
/// still be counted.
#[cfg(test)]
static AFTER_RELEASE: Mutex<Option<(String, Arc<std::sync::Barrier>)>> = Mutex::new(None);

#[cfg(test)]
fn after_release(operation_id: &str) {
    let barrier = AFTER_RELEASE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .filter(|(hooked, _)| hooked == operation_id)
        .map(|(_, barrier)| Arc::clone(barrier));
    if let Some(barrier) = barrier {
        barrier.wait();
    }
}

/// Releases an operation's entry however its call ends (see `release`).
///
/// The slot is an `Option` so `drop` can let go of this call's handle while
/// it still holds the cache lock. A field would be dropped only after
/// `drop` returns, outside the lock: two calls failing at once could then
/// both read a count of 3 and both keep the entry, leaving it running
/// forever with no one to finish it.
struct Release<'a> {
    cache: &'a Mutex<OperationCache>,
    key: Key,
    slot: Option<Slot>,
}

impl Drop for Release<'_> {
    fn drop(&mut self) {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = self.slot.take() {
            cache.release(&self.key, &slot);
            // Under the lock, so the next `release` already counts without it.
            drop(slot);
        }
        drop(cache);
        #[cfg(test)]
        after_release(&self.key.operation);
    }
}

/// Takes `operationId` out of the params of a deduplicated RPC. Other RPCs
/// keep their params untouched and return `None`.
pub(super) fn take_operation_id(
    method: &str,
    params: &mut Value,
) -> Result<Option<String>, AppError> {
    if !DEDUPED_METHODS.contains(&method) {
        return Ok(None);
    }
    let Some(raw) = params
        .as_object_mut()
        .and_then(|map| map.remove("operationId"))
    else {
        return Ok(None);
    };
    match raw {
        Value::Null => Ok(None),
        Value::String(id) if !id.trim().is_empty() && id.len() <= MAX_OPERATION_ID_LEN => {
            Ok(Some(id))
        }
        _ => Err(AppError::domain(
            "bridge_invalid_operation",
            "The operation id must be a short, non-empty string",
        )),
    }
}

/// Runs `run` once per `(vault_id, device_id, operation_id)` while its result
/// is kept.
///
/// The first call must not be cancelled while it runs: a retry waiting on the
/// same slot would then run the call itself. The Host awaits RPCs outside its
/// `select!`, so a dropped socket does not cancel them.
pub(super) async fn run_once<F, Fut>(
    cache: &Mutex<OperationCache>,
    vault_id: &str,
    device_id: &str,
    operation_id: &str,
    run: F,
) -> Result<Value, AppError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Value, AppError>>,
{
    let key = Key::new(vault_id, device_id, operation_id);
    let slot = cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .slot(&key, Instant::now())?;
    // A failure, a panic or a dropped future must not leave the entry behind:
    // it would hold one of the device's places until the desktop restarts.
    // The guard owns this call's only handle on the slot (see `Release`).
    let mut release = Release {
        cache,
        key,
        slot: None,
    };
    let slot = release.slot.insert(slot);
    let value = slot.get_or_try_init(run).await.cloned()?;
    cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .finish(&release.key, slot, Instant::now());
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const VAULT: &str = "vault";

    fn key(device: &str, operation: &str) -> Key {
        Key::new(VAULT, device, operation)
    }

    async fn import(
        cache: &Mutex<OperationCache>,
        runs: &AtomicUsize,
        device: &str,
        operation: &str,
    ) -> Result<Value, AppError> {
        run_once(cache, VAULT, device, operation, || async {
            let run = runs.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(json!({ "run": run }))
        })
        .await
    }

    /// Store a result for `operation` as of `at`, as a finished call would.
    fn stored(cache: &mut OperationCache, device: &str, operation: &str, at: Instant) {
        let id = key(device, operation);
        let slot = cache.slot(&id, at).expect("slot");
        let _ = slot.set(json!(operation));
        cache.finish(&id, &slot, at);
    }

    fn kept(cache: &OperationCache, device: &str, operation: &str) -> bool {
        cache.entries.contains_key(&key(device, operation))
    }

    #[tokio::test]
    async fn the_same_operation_id_sent_twice_runs_once() {
        let cache = Mutex::new(OperationCache::default());
        let runs = AtomicUsize::new(0);
        let first = import(&cache, &runs, "tab", "op-1").await.expect("first");
        let retry = import(&cache, &runs, "tab", "op-1").await.expect("retry");
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(first, retry);
        // Another operation, or the same id from another device, runs.
        import(&cache, &runs, "tab", "op-2")
            .await
            .expect("other operation");
        import(&cache, &runs, "phone", "op-1")
            .await
            .expect("other device");
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_retry_during_the_first_call_waits_for_its_result() {
        let cache = Mutex::new(OperationCache::default());
        let runs = AtomicUsize::new(0);
        let counter = &runs;
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let first = run_once(&cache, VAULT, "tab", "op", move || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = wait.await;
            Ok(json!("imported"))
        });
        let retry = import(&cache, &runs, "tab", "op");
        let (first, retry, ()) = tokio::join!(first, retry, async {
            tokio::task::yield_now().await;
            let _ = release.send(());
        });
        assert_eq!(first.expect("first"), json!("imported"));
        assert_eq!(retry.expect("retry"), json!("imported"));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failed_call_is_not_kept() {
        let cache = Mutex::new(OperationCache::default());
        let runs = AtomicUsize::new(0);
        let failed = run_once(&cache, VAULT, "tab", "op", || async {
            runs.fetch_add(1, Ordering::SeqCst);
            Err(AppError::message("Drive is offline"))
        })
        .await;
        assert!(failed.is_err());
        import(&cache, &runs, "tab", "op").await.expect("retry");
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_retry_waiting_on_a_failed_first_call_runs_once_itself() {
        let cache = Mutex::new(OperationCache::default());
        let runs = AtomicUsize::new(0);
        let counter = &runs;
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let first = run_once(&cache, VAULT, "tab", "op", move || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = wait.await;
            Err(AppError::message("Drive is offline"))
        });
        let retry = import(&cache, &runs, "tab", "op");
        let (first, retry, ()) = tokio::join!(first, retry, async {
            tokio::task::yield_now().await;
            let _ = release.send(());
        });
        assert!(first.is_err(), "the first call reports its own failure");
        // The waiting retry did not get the same error: it ran the call.
        assert_eq!(retry.expect("retry"), json!({ "run": 2 }));
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        // Its result is kept for the next retry.
        let again = import(&cache, &runs, "tab", "op").await.expect("kept");
        assert_eq!(again, json!({ "run": 2 }));
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_waiting_retry_keeps_the_entry_until_it_ends_too() {
        let cache = Mutex::new(OperationCache::default());
        let runs = AtomicUsize::new(0);
        let counter = &runs;
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let first = run_once(&cache, VAULT, "tab", "op", move || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = wait.await;
            Err(AppError::message("Drive is offline"))
        });
        let retry = run_once(&cache, VAULT, "tab", "op", || async {
            counter.fetch_add(1, Ordering::SeqCst);
            Err(AppError::message("Drive is still offline"))
        });
        let (first, retry, ()) = tokio::join!(first, retry, async {
            tokio::task::yield_now().await;
            let _ = release.send(());
        });
        assert!(first.is_err() && retry.is_err());
        // Each ran once; the last one to end took the entry with it.
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        assert!(cache.lock().unwrap().entries.is_empty());
    }

    /// DD3-R1: calls of one operation that fail at the same moment on
    /// different threads must not leave the entry behind. A smoke test of
    /// real calls; `two_releases_at_once_leave_no_entry` forces the order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn calls_failing_at_once_on_several_threads_leave_no_entry() {
        const ROUNDS: usize = 100;
        const CALLS: usize = 4;
        let cache = Arc::new(Mutex::new(OperationCache::default()));
        for round in 0..ROUNDS {
            let start = Arc::new(tokio::sync::Barrier::new(CALLS));
            let calls: Vec<_> = (0..CALLS)
                .map(|_| {
                    let cache = Arc::clone(&cache);
                    let start = Arc::clone(&start);
                    tokio::spawn(async move {
                        start.wait().await;
                        run_once(&cache, VAULT, "tab", "op", || async {
                            Err::<Value, _>(AppError::message("Drive is offline"))
                        })
                        .await
                    })
                })
                .collect();
            for call in calls {
                assert!(call.await.expect("no panic").is_err());
            }
            let entries = cache.lock().unwrap().entries.len();
            assert_eq!(entries, 0, "round {round} left the entry behind");
        }
    }

    /// DD3-R1, forced: two failed calls of one operation release at once.
    /// The hook holds each at the end of `drop` until both got there, so a
    /// handle still alive at that point (dropped as a field, outside the
    /// lock) would make both see a count of 3 and keep the entry.
    #[test]
    fn two_releases_at_once_leave_no_entry() {
        const HOOKED: &str = "hooked";
        let cache = Mutex::new(OperationCache::default());
        let id = key("tab", HOOKED);
        *AFTER_RELEASE.lock().unwrap() =
            Some((HOOKED.to_string(), Arc::new(std::sync::Barrier::new(2))));
        let handle = || Release {
            cache: &cache,
            key: id.clone(),
            slot: Some(
                cache
                    .lock()
                    .unwrap()
                    .slot(&id, Instant::now())
                    .expect("slot"),
            ),
        };
        let (first, second) = (handle(), handle());
        assert_eq!(Arc::strong_count(first.slot.as_ref().expect("slot")), 3);
        std::thread::scope(|scope| {
            let a = std::thread::Builder::new()
                .spawn_scoped(scope, move || drop(first))
                .expect("thread");
            let b = std::thread::Builder::new()
                .spawn_scoped(scope, move || drop(second))
                .expect("thread");
            a.join().expect("first release");
            b.join().expect("second release");
        });
        *AFTER_RELEASE.lock().unwrap() = None;
        assert!(
            cache.lock().unwrap().entries.is_empty(),
            "entry left behind"
        );
    }

    /// DD3R-1: the desktop switched Vaults while a call of the old one still
    /// runs. The same id in the new Vault is a new operation: it runs there
    /// instead of getting the old Vault's result.
    #[tokio::test]
    async fn the_same_id_in_another_vault_runs_again_while_the_first_call_runs() {
        let cache = Mutex::new(OperationCache::default());
        let runs = AtomicUsize::new(0);
        let counter = &runs;
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let first = run_once(&cache, "vault-a", "tab", "op", move || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = wait.await;
            Ok(json!("imported into A"))
        });
        let retry = async {
            tokio::task::yield_now().await;
            assert!(cache
                .lock()
                .unwrap()
                .entries
                .contains_key(&Key::new("vault-a", "tab", "op")));
            let retry = run_once(&cache, "vault-b", "tab", "op", || async {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(json!("imported into B"))
            })
            .await;
            let _ = release.send(());
            retry
        };
        let (first, retry) = tokio::join!(first, retry);
        assert_eq!(first.expect("first"), json!("imported into A"));
        assert_eq!(retry.expect("retry"), json!("imported into B"));
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        // Each Vault answers a later retry with its own result.
        let again = |vault: &'static str| {
            run_once(&cache, vault, "tab", "op", || async {
                panic!("a kept result must answer the retry")
            })
        };
        assert_eq!(again("vault-a").await.expect("a"), json!("imported into A"));
        assert_eq!(again("vault-b").await.expect("b"), json!("imported into B"));
    }

    #[tokio::test]
    async fn a_removed_device_runs_the_same_id_again() {
        let cache = Mutex::new(OperationCache::default());
        let runs = AtomicUsize::new(0);
        import(&cache, &runs, "tab", "op").await.expect("first");
        import(&cache, &runs, "phone", "op")
            .await
            .expect("other device");
        cache.lock().unwrap().forget_device_results("tab");
        assert_eq!(
            import(&cache, &runs, "tab", "op").await.expect("again"),
            json!({ "run": 3 })
        );
        // The other device still gets its kept result.
        assert_eq!(
            import(&cache, &runs, "phone", "op").await.expect("kept"),
            json!({ "run": 2 })
        );
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn forgetting_a_device_keeps_its_running_call_and_its_waiter() {
        let cache = Mutex::new(OperationCache::default());
        let runs = AtomicUsize::new(0);
        let counter = &runs;
        import(&cache, &runs, "tab", "done").await.expect("stored");
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let first = run_once(&cache, VAULT, "tab", "running", move || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = wait.await;
            Ok(json!("imported"))
        });
        let retry = run_once(&cache, VAULT, "tab", "running", || async {
            panic!("the retry must wait for the running call, not run again")
        });
        let (first, retry, ()) = tokio::join!(first, retry, async {
            tokio::task::yield_now().await;
            // Removed while the call runs.
            cache.lock().unwrap().forget_device_results("tab");
            {
                let cache = cache.lock().unwrap();
                assert!(kept(&cache, "tab", "running"), "running call kept");
                assert!(!kept(&cache, "tab", "done"), "stored result forgotten");
            }
            let _ = release.send(());
        });
        assert_eq!(first.expect("first"), json!("imported"));
        assert_eq!(retry.expect("retry"), json!("imported"));
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn failed_calls_do_not_use_up_the_device_limit() {
        let cache = Mutex::new(OperationCache::default());
        let runs = AtomicUsize::new(0);
        // A definite error makes the tablet send a new id next time.
        for index in 0..PER_DEVICE {
            run_once(&cache, VAULT, "tab", &format!("failed-{index}"), || async {
                Err(AppError::message("Drive is offline"))
            })
            .await
            .expect_err("failed");
        }
        // The next one runs instead of getting `bridge_operations_busy`.
        import(&cache, &runs, "tab", "after")
            .await
            .expect("still runs");
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        let cache = cache.lock().unwrap();
        assert_eq!(cache.entries.len(), 1, "no failed call left behind");
        assert!(kept(&cache, "tab", "after"));
    }

    #[tokio::test]
    async fn a_dropped_or_panicked_call_leaves_no_entry() {
        let cache = Mutex::new(OperationCache::default());
        {
            let call = run_once(&cache, VAULT, "tab", "dropped", || {
                std::future::pending::<Result<Value, AppError>>()
            });
            tokio::pin!(call);
            tokio::select! {
                biased;
                _ = &mut call => unreachable!("the call never finishes"),
                () = std::future::ready(()) => {}
            }
            assert!(
                kept(&cache.lock().unwrap(), "tab", "dropped"),
                "running call kept"
            );
        }
        assert!(
            cache.lock().unwrap().entries.is_empty(),
            "dropped call released"
        );

        let cache = Arc::new(cache);
        let shared = Arc::clone(&cache);
        let panicked = tokio::spawn(async move {
            run_once(&shared, VAULT, "tab", "panicked", || async {
                panic!("the import crashed")
            })
            .await
        })
        .await;
        assert!(panicked.is_err_and(|error| error.is_panic()));
        assert!(
            cache.lock().unwrap().entries.is_empty(),
            "panicked call released"
        );
    }

    #[tokio::test]
    async fn a_running_call_survives_a_full_cache_and_its_retry_still_waits() {
        let cache = Mutex::new(OperationCache::default());
        let runs = AtomicUsize::new(0);
        let counter = &runs;
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let first = run_once(&cache, VAULT, "tab", "big-import", move || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = wait.await;
            Ok(json!("imported"))
        });
        let flood_then_retry = async {
            tokio::task::yield_now().await;
            // Other devices, and this one, fill every limit meanwhile.
            for device in ["phone", "laptop", "watch", "tv", "car"] {
                for index in 0..PER_DEVICE {
                    import(&cache, &runs, device, &format!("op-{index}"))
                        .await
                        .expect("flood");
                }
            }
            for index in 0..PER_DEVICE - 1 {
                import(&cache, &runs, "tab", &format!("op-{index}"))
                    .await
                    .expect("own flood");
            }
            {
                let cache = cache.lock().unwrap();
                assert!(cache.entries.len() <= CAPACITY + 1);
                assert!(kept(&cache, "tab", "big-import"), "running call kept");
            }
            let retry = run_once(&cache, VAULT, "tab", "big-import", || async {
                panic!("the retry must wait for the first call, not run again")
            });
            let (retry, ()) = tokio::join!(retry, async {
                tokio::task::yield_now().await;
                let _ = release.send(());
            });
            retry
        };
        let (first, retry) = tokio::join!(first, flood_then_retry);
        assert_eq!(first.expect("first"), json!("imported"));
        assert_eq!(retry.expect("retry"), json!("imported"));
    }

    #[test]
    fn a_running_call_never_expires_and_a_result_counts_from_when_it_was_stored() {
        let mut cache = OperationCache::default();
        let start = Instant::now();
        let running = cache.slot(&key("tab", "running"), start).expect("slot");
        let later = start + TTL * 3;
        assert!(Arc::ptr_eq(
            &running,
            &cache
                .slot(&key("tab", "running"), later)
                .expect("same slot")
        ));
        // Stored at `later`, so it lives a full TTL from then.
        let _ = running.set(json!(1));
        cache.finish(&key("tab", "running"), &running, later);
        let almost = later + TTL - Duration::from_secs(1);
        assert!(cache
            .slot(&key("tab", "running"), almost)
            .expect("kept")
            .initialized());
        assert!(!cache
            .slot(&key("tab", "running"), later + TTL)
            .expect("expired")
            .initialized());
    }

    #[test]
    fn each_device_has_its_own_limit() {
        let mut cache = OperationCache::default();
        let start = Instant::now();
        stored(&mut cache, "tab", "mine", start);
        for index in 0..CAPACITY {
            let at = start + Duration::from_millis(index as u64 + 1);
            stored(&mut cache, "phone", &format!("op-{index}"), at);
        }
        // The flooding device only pushed out its own results.
        assert!(kept(&cache, "tab", "mine"));
        let phone = cache
            .entries
            .keys()
            .filter(|id| id.device == "phone")
            .count();
        assert_eq!(phone, PER_DEVICE);
        assert!(!kept(&cache, "phone", "op-0"));
        assert!(kept(&cache, "phone", &format!("op-{}", CAPACITY - 1)));
    }

    #[test]
    fn a_device_with_only_running_calls_is_told_to_wait() {
        let mut cache = OperationCache::default();
        let start = Instant::now();
        for index in 0..PER_DEVICE {
            cache
                .slot(&key("tab", &format!("op-{index}")), start)
                .expect("running");
        }
        let error = cache
            .slot(&key("tab", "one-more"), start)
            .expect_err("full");
        assert_eq!(error.code(), "bridge_operations_busy");
        // Other devices are unaffected.
        cache
            .slot(&key("phone", "op"), start)
            .expect("other device");
    }

    #[test]
    fn only_the_three_methods_take_an_operation_id() {
        let mut params = json!({ "fileId": "f", "operationId": "op-1" });
        let taken = take_operation_id("gdrive_import", &mut params).expect("valid");
        assert_eq!(taken.as_deref(), Some("op-1"));
        assert_eq!(params, json!({ "fileId": "f" }));
        let mut other = json!({ "path": "a", "operationId": "op-1" });
        assert_eq!(
            take_operation_id("vault_mkdir", &mut other).expect("other"),
            None
        );
        assert_eq!(other["operationId"], "op-1");
        let mut old_client = json!({ "prompt": "hi" });
        assert_eq!(
            take_operation_id("agent_run_once", &mut old_client).expect("no id"),
            None
        );
        let error = take_operation_id("paper_import_local_pdf", &mut json!({ "operationId": " " }))
            .expect_err("blank id");
        assert_eq!(error.code(), "bridge_invalid_operation");
    }
}

//! Shared registry for long-running work (local analysis/alignment today, the
//! loopback agent API later): queue state, progress and cooperative cancellation.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            JobState::Done | JobState::Failed | JobState::Cancelled
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub kind: String,
    pub state: JobState,
    /// 0.0..=1.0.
    pub progress: f32,
    pub message: String,
    pub error: Option<String>,
    pub track_id: Option<i64>,
    pub audio_hash: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

/// Cooperative cancellation handle handed to the task that runs a job.
#[derive(Debug, Clone)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

struct JobEntry {
    job: Job,
    cancel: Arc<AtomicBool>,
}

/// Thread-safe job registry. A job starts queued, a worker calls `start` and
/// reports progress; cancellation only flips the token, the worker decides when
/// to stop and calls `complete`/`fail`.
pub struct JobManager {
    entries: Mutex<HashMap<String, JobEntry>>,
    seq: AtomicU64,
}

impl Default for JobManager {
    fn default() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(0),
        }
    }
}

impl JobManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn create(
        &self,
        kind: &str,
        track_id: Option<i64>,
        audio_hash: Option<String>,
    ) -> (String, CancelToken) {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let now = now_ms();
        let id = format!("job-{now}-{seq}");
        let cancel = Arc::new(AtomicBool::new(false));
        let job = Job {
            id: id.clone(),
            kind: kind.to_string(),
            state: JobState::Queued,
            progress: 0.0,
            message: String::new(),
            error: None,
            track_id,
            audio_hash,
            created_at: now,
            updated_at: now,
        };
        self.lock().insert(
            id.clone(),
            JobEntry {
                job,
                cancel: Arc::clone(&cancel),
            },
        );
        (id, CancelToken(cancel))
    }

    pub fn start(&self, id: &str) -> bool {
        self.update_entry(id, |job| {
            if job.state != JobState::Queued {
                return false;
            }
            job.state = JobState::Running;
            true
        })
    }

    /// Ignores updates for jobs that already finished or were cancelled.
    pub fn progress(&self, id: &str, progress: f32, message: &str) {
        self.update_entry(id, |job| {
            if job.state != JobState::Running {
                return false;
            }
            job.progress = if progress.is_finite() {
                progress.clamp(0.0, 1.0)
            } else {
                0.0
            };
            job.message = message.to_string();
            true
        });
    }

    pub fn complete(&self, id: &str) -> bool {
        self.update_entry(id, |job| {
            if job.state != JobState::Running {
                return false;
            }
            job.state = JobState::Done;
            job.progress = 1.0;
            true
        })
    }

    pub fn fail(&self, id: &str, error: &str) -> bool {
        self.update_entry(id, |job| {
            if job.state != JobState::Running {
                return false;
            }
            job.state = JobState::Failed;
            job.error = Some(error.to_string());
            true
        })
    }

    /// Marks a queued/running job cancelled and flips its token. Returns false
    /// when the job is unknown or already terminal.
    pub fn cancel(&self, id: &str) -> bool {
        let mut entries = self.lock();
        let Some(entry) = entries.get_mut(id) else {
            return false;
        };
        if entry.job.state.is_terminal() {
            return false;
        }
        entry.cancel.store(true, Ordering::Relaxed);
        entry.job.state = JobState::Cancelled;
        entry.job.updated_at = now_ms();
        true
    }

    pub fn is_cancelled(&self, id: &str) -> bool {
        self.lock()
            .get(id)
            .is_some_and(|entry| entry.cancel.load(Ordering::Relaxed))
    }

    pub fn get(&self, id: &str) -> Option<Job> {
        self.lock().get(id).map(|entry| entry.job.clone())
    }

    /// Newest first.
    pub fn list(&self) -> Vec<Job> {
        let mut jobs: Vec<Job> = self
            .lock()
            .values()
            .map(|entry| entry.job.clone())
            .collect();
        jobs.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.id.cmp(&a.id))
        });
        jobs
    }

    fn update_entry(&self, id: &str, update: impl FnOnce(&mut Job) -> bool) -> bool {
        let mut entries = self.lock();
        let Some(entry) = entries.get_mut(id) else {
            return false;
        };
        if !update(&mut entry.job) {
            return false;
        }
        entry.job.updated_at = now_ms();
        true
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, JobEntry>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_lifecycle_reports_progress_and_completion() {
        let jobs = JobManager::new();
        let (id, token) = jobs.create("align", Some(7), Some("abc".into()));

        let queued = jobs.get(&id).unwrap();
        assert_eq!(queued.state, JobState::Queued);
        assert_eq!(queued.track_id, Some(7));
        assert!(!token.is_cancelled());

        assert!(jobs.start(&id));
        assert!(!jobs.start(&id), "a running job cannot start twice");
        jobs.progress(&id, 0.5, "half");
        let running = jobs.get(&id).unwrap();
        assert_eq!(running.state, JobState::Running);
        assert_eq!(running.progress, 0.5);
        assert_eq!(running.message, "half");

        assert!(jobs.complete(&id));
        let done = jobs.get(&id).unwrap();
        assert_eq!(done.state, JobState::Done);
        assert_eq!(done.progress, 1.0);
        assert!(!jobs.cancel(&id), "a finished job cannot be cancelled");
    }

    #[test]
    fn cancel_flips_the_token_and_freezes_the_job() {
        let jobs = JobManager::new();
        let (id, token) = jobs.create("analyze", None, None);
        assert!(jobs.start(&id));

        assert!(jobs.cancel(&id));
        assert!(token.is_cancelled());
        assert!(jobs.is_cancelled(&id));
        assert_eq!(jobs.get(&id).unwrap().state, JobState::Cancelled);
        assert!(!jobs.cancel(&id));

        jobs.progress(&id, 0.9, "late");
        assert!(!jobs.complete(&id));
        let job = jobs.get(&id).unwrap();
        assert_eq!(job.state, JobState::Cancelled);
        assert_eq!(job.progress, 0.0);
    }

    #[test]
    fn failure_keeps_the_error_and_unknown_ids_are_ignored() {
        let jobs = JobManager::new();
        let (id, _) = jobs.create("repair", None, None);
        assert!(jobs.start(&id));
        assert!(jobs.fail(&id, "modelo no disponible"));
        let job = jobs.get(&id).unwrap();
        assert_eq!(job.state, JobState::Failed);
        assert_eq!(job.error.as_deref(), Some("modelo no disponible"));

        assert!(jobs.get("missing").is_none());
        assert!(!jobs.start("missing"));
        assert!(!jobs.cancel("missing"));
        assert!(!jobs.is_cancelled("missing"));
    }

    #[test]
    fn progress_is_clamped_and_non_finite_values_reset_to_zero() {
        let jobs = JobManager::new();
        let (id, _) = jobs.create("analyze", None, None);
        jobs.start(&id);

        jobs.progress(&id, 2.5, "");
        assert_eq!(jobs.get(&id).unwrap().progress, 1.0);
        jobs.progress(&id, -1.0, "");
        assert_eq!(jobs.get(&id).unwrap().progress, 0.0);
        jobs.progress(&id, f32::NAN, "");
        assert_eq!(jobs.get(&id).unwrap().progress, 0.0);
    }

    #[test]
    fn list_returns_newest_first() {
        let jobs = JobManager::new();
        let (first, _) = jobs.create("align", None, None);
        let (second, _) = jobs.create("align", None, None);
        let listed = jobs.list();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, second);
        assert_eq!(listed[1].id, first);
    }
}

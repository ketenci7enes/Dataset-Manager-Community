use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tauri::Emitter;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobProgressPayload {
    pub kind: String,
    pub processed: usize,
    pub total: usize,
    pub percent: u8,
    pub message: Option<String>,
}

static JOB_CANCEL: AtomicBool = AtomicBool::new(false);

pub struct JobGuard;

impl Drop for JobGuard {
    fn drop(&mut self) {
        JOB_CANCEL.store(false, Ordering::SeqCst);
    }
}

pub fn start_job() -> JobGuard {
    JOB_CANCEL.store(false, Ordering::SeqCst);
    JobGuard
}

pub fn cancel_job() {
    JOB_CANCEL.store(true, Ordering::SeqCst);
}

pub fn is_job_cancelled() -> bool {
    JOB_CANCEL.load(Ordering::SeqCst)
}

pub fn check_job_cancelled() -> Result<(), String> {
    if is_job_cancelled() {
        Err("Operation cancelled".to_string())
    } else {
        Ok(())
    }
}

pub type ProgressCallback<'a> = &'a (dyn Fn(usize, usize, Option<&str>) + Sync);

pub fn make_throttled_emitter(
    app: tauri::AppHandle,
    kind: &'static str,
) -> impl Fn(usize, usize, Option<&str>) + Sync + Send {
    let last = AtomicUsize::new(usize::MAX);
    move |processed: usize, total: usize, message: Option<&str>| {
        if total == 0 {
            let percent = 0u8;
            let should_emit = if processed == 0 || processed % 25 == 0 {
                last.swap(processed, Ordering::Relaxed) != processed
            } else {
                false
            };
            if should_emit {
                let _ = app.emit(
                    "job-progress",
                    JobProgressPayload {
                        kind: kind.to_string(),
                        processed,
                        total,
                        percent,
                        message: message.map(str::to_string),
                    },
                );
            }
        } else {
            let percent = ((processed.saturating_mul(100)) / total).min(100) as u8;
            let should_emit = if processed == 0 || processed >= total {
                last.store(percent as usize, Ordering::Relaxed);
                true
            } else {
                loop {
                    let prev = last.load(Ordering::Relaxed);
                    if prev != usize::MAX && (percent as usize) <= prev {
                        break false;
                    }
                    if last
                        .compare_exchange_weak(
                            prev,
                            percent as usize,
                            Ordering::Relaxed,
                            Ordering::Relaxed,
                        )
                        .is_ok()
                    {
                        break true;
                    }
                }
            };
            if should_emit {
                let _ = app.emit(
                    "job-progress",
                    JobProgressPayload {
                        kind: kind.to_string(),
                        processed,
                        total,
                        percent,
                        message: message.map(str::to_string),
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn cancel_job_sets_flag_and_error() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        JOB_CANCEL.store(false, Ordering::SeqCst);
        assert!(!is_job_cancelled());
        assert!(check_job_cancelled().is_ok());

        cancel_job();
        assert!(is_job_cancelled());
        assert_eq!(
            check_job_cancelled(),
            Err("Operation cancelled".to_string())
        );

        JOB_CANCEL.store(false, Ordering::SeqCst);
    }

    #[test]
    fn start_job_clears_prior_cancel_and_drop_resets_flag() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        cancel_job();
        assert!(is_job_cancelled());

        {
            let _guard = start_job();
            assert!(!is_job_cancelled());
            assert!(check_job_cancelled().is_ok());
            cancel_job();
            assert!(is_job_cancelled());
        }

        assert!(!is_job_cancelled());
        assert!(check_job_cancelled().is_ok());
    }
}

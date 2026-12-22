use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default)]
pub struct ShutdownState {
    accepting: AtomicBool,
    shutdown_started: AtomicBool,
    finished_report: std::sync::Mutex<Option<ShutdownReport>>,
}

impl ShutdownState {
    pub fn new() -> Self {
        Self {
            accepting: AtomicBool::new(true),
            shutdown_started: AtomicBool::new(false),
            finished_report: std::sync::Mutex::new(None),
        }
    }

    pub fn begin(&self) -> bool {
        self.accepting.store(false, Ordering::Release);
        !self.shutdown_started.swap(true, Ordering::AcqRel)
    }

    pub fn is_started(&self) -> bool {
        self.shutdown_started.load(Ordering::Acquire)
    }

    pub fn get_finished_report(&self) -> Option<ShutdownReport> {
        self.finished_report
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub fn set_finished_report(&self, report: ShutdownReport) {
        if let Ok(mut guard) = self.finished_report.lock() {
            *guard = Some(report);
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShutdownReport {
    pub unfinished_task_ids: Vec<String>,
    pub dispatcher_drained: bool,
    pub dispatcher_remaining_events: usize,
    pub dispatcher_timed_out: bool,
    pub unfinished_stages: Vec<String>,
}

impl Default for ShutdownReport {
    fn default() -> Self {
        Self {
            unfinished_task_ids: Vec::new(),
            dispatcher_drained: true,
            dispatcher_remaining_events: 0,
            dispatcher_timed_out: false,
            unfinished_stages: Vec::new(),
        }
    }
}

impl ShutdownReport {
    pub fn is_clean(&self) -> bool {
        self.unfinished_task_ids.is_empty()
            && self.dispatcher_drained
            && self.dispatcher_remaining_events == 0
            && !self.dispatcher_timed_out
            && self.unfinished_stages.is_empty()
    }
}

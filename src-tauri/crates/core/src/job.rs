//! 오래 걸리는 작업(스캔, 해시, 실행)의 진행 보고와 취소. (NFR-0000-01)

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::error::CoreError;
use crate::history::Task;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Scan,
    Hash,
    Execute,
    Undo,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub stage: Stage,
    /// 처리 중인 디렉터리의 표시 이름.
    pub directory: String,
    /// 실행 중인 작업. 스캔과 되돌리기에서는 `None`.
    pub task: Option<Task>,
    pub done: u64,
    /// 0이면 전체를 아직 모른다.
    pub total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// 처리 중인 파일 이름.
    pub current: Option<String>,
}

impl Progress {
    pub fn new(stage: Stage, directory: &str) -> Self {
        Self {
            stage,
            directory: directory.to_string(),
            task: None,
            done: 0,
            total: 0,
            bytes_done: 0,
            bytes_total: 0,
            current: None,
        }
    }

    pub fn task(mut self, task: Task) -> Self {
        self.task = Some(task);
        self
    }

    pub fn count(mut self, done: u64, total: u64) -> Self {
        (self.done, self.total) = (done, total);
        self
    }

    pub fn bytes(mut self, done: u64, total: u64) -> Self {
        (self.bytes_done, self.bytes_total) = (done, total);
        self
    }

    pub fn current(mut self, name: &str) -> Self {
        self.current = Some(name.to_string());
        self
    }
}

/// 진행 보고는 너무 잦지 않게 이 간격으로 줄인다.
const REPORT_INTERVAL: Duration = Duration::from_millis(60);

type Sink = Box<dyn Fn(Progress) + Send + Sync>;

pub struct Job {
    cancelled: Arc<AtomicBool>,
    sink: Sink,
    interval: Duration,
    last_report: Mutex<Option<Instant>>,
}

impl Job {
    pub fn new(cancelled: Arc<AtomicBool>, sink: Sink) -> Self {
        Self {
            cancelled,
            sink,
            interval: REPORT_INTERVAL,
            last_report: Mutex::new(None),
        }
    }

    /// 진행 보고를 하나도 버리지 않는 작업. 보고 횟수에 기대는 테스트가 기계 속도에 흔들리지 않게 한다.
    #[cfg(test)]
    pub fn unthrottled(cancelled: Arc<AtomicBool>, sink: Sink) -> Self {
        Self {
            interval: Duration::ZERO,
            ..Self::new(cancelled, sink)
        }
    }

    /// 진행 보고를 버리는 작업. 테스트용.
    pub fn silent() -> Self {
        Self::new(Arc::new(AtomicBool::new(false)), Box::new(|_| {}))
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// 취소됐으면 오류를 돌려준다.
    pub fn check(&self) -> Result<(), CoreError> {
        if self.is_cancelled() {
            Err(CoreError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// 진행 상황을 알린다. 직전 보고 후 충분한 시간이 지나지 않았으면 버린다.
    pub fn report(&self, progress: Progress) {
        let mut last = self.last_report.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|at| at.elapsed() < self.interval) {
            return;
        }
        *last = Some(Instant::now());
        drop(last);
        (self.sink)(progress);
    }

    /// 버리지 않고 반드시 알린다. 단계의 시작과 끝에 쓴다.
    pub fn report_now(&self, progress: Progress) {
        *self.last_report.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        (self.sink)(progress);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttles_frequent_reports_but_never_forced_ones() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let job = Job::new(
            Arc::new(AtomicBool::new(false)),
            Box::new(move |p: Progress| sink.lock().unwrap().push(p.done)),
        );
        for done in 0..100 {
            job.report(Progress::new(Stage::Scan, "d").count(done, 100));
        }
        job.report_now(Progress::new(Stage::Scan, "d").count(100, 100));

        let seen = seen.lock().unwrap();
        assert_eq!(seen.first(), Some(&0));
        assert_eq!(seen.last(), Some(&100));
        assert!(seen.len() < 20, "{}", seen.len());
    }

    #[test]
    fn check_fails_after_cancel() {
        let job = Job::silent();
        assert_eq!(job.check(), Ok(()));
        job.cancel();
        assert_eq!(job.check(), Err(CoreError::Cancelled));
    }
}

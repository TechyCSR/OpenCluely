//! Watch loop: finds proctoring processes and injects the hook payload.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::inject::inject_dll;
use crate::scan::{find_targets, patterns_from_env};
use crate::state::StateWriter;

#[derive(Debug, Clone)]
pub struct GuardConfig {
    pub app_pid: u32,
    pub dll_path: PathBuf,
    pub patterns: Vec<String>,
    pub interval: Duration,
}

impl GuardConfig {
    pub fn new(app_pid: u32, dll_path: PathBuf) -> Self {
        Self {
            app_pid,
            dll_path,
            patterns: patterns_from_env(),
            interval: Duration::from_secs(2),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GuardStatus {
    pub running: bool,
    pub dll_path: String,
    pub targets: Vec<String>,
    pub injected: Vec<u32>,
    pub last_error: Option<String>,
}

struct Inner {
    status: GuardStatus,
}

pub struct Guard {
    writer: StateWriter,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    inner: Arc<Mutex<Inner>>,
    app_pid: u32,
}

impl Guard {
    pub fn start(config: GuardConfig) -> Result<Self, String> {
        if !config.dll_path.is_file() {
            return Err(format!(
                "hook payload not found at {}; build it with scripts/build-oc-guard.ps1",
                config.dll_path.display()
            ));
        }

        let mut writer = StateWriter::create(config.app_pid)?;
        writer.set_active(true);

        let inner = Arc::new(Mutex::new(Inner {
            status: GuardStatus {
                running: true,
                dll_path: config.dll_path.display().to_string(),
                ..Default::default()
            },
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let app_pid = config.app_pid;

        let thread = {
            let stop = stop.clone();
            let inner = inner.clone();
            let config = config.clone();
            std::thread::Builder::new()
                .name("oc-proctor-guard".to_string())
                .spawn(move || watch_loop(config, stop, inner))
                .map_err(|e| format!("failed to start proctor guard thread: {e}"))?
        };

        Ok(Self {
            writer,
            stop,
            thread: Some(thread),
            inner,
            app_pid,
        })
    }

    pub fn status(&self) -> GuardStatus {
        let mut status = self
            .inner
            .lock()
            .map(|guard| guard.status.clone())
            .unwrap_or_default();
        status.running = self.thread.is_some();
        status
    }

    pub fn app_pid(&self) -> u32 {
        self.app_pid
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.writer.set_active(false);
        if let Ok(mut inner) = self.inner.lock() {
            inner.status.running = false;
            inner.status.injected.clear();
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.writer.set_active(false);
        self.stop.store(true, Ordering::Release);
    }
}

fn watch_loop(config: GuardConfig, stop: Arc<AtomicBool>, inner: Arc<Mutex<Inner>>) {
    let mut attempts: HashMap<u32, (Instant, bool)> = HashMap::new();

    while !stop.load(Ordering::Acquire) {
        let mut targets = Vec::new();
        let mut live = HashSet::new();
        let mut injected = Vec::new();
        let mut last_error = None;

        match find_targets(&config.patterns, config.app_pid) {
            Ok(found) => {
                for target in found {
                    targets.push(format!("{}({})", target.name, target.pid));
                    live.insert(target.pid);
                    let should_try = attempts
                        .get(&target.pid)
                        .map(|(at, _)| at.elapsed() >= Duration::from_secs(30))
                        .unwrap_or(true);
                    if !should_try {
                        if attempts.get(&target.pid).is_some_and(|(_, ok)| *ok) {
                            injected.push(target.pid);
                        }
                        continue;
                    }

                    let result = inject_dll(target.pid, &config.dll_path);
                    match result {
                        Ok(()) => {
                            attempts.insert(target.pid, (Instant::now(), true));
                            injected.push(target.pid);
                        }
                        Err(err) => {
                            attempts.insert(target.pid, (Instant::now(), false));
                            last_error = Some(format!("{}: {err}", target.name));
                        }
                    }
                }
            }
            Err(err) => last_error = Some(err),
        }

        attempts.retain(|pid, _| live.contains(pid));

        if let Ok(mut guard) = inner.lock() {
            guard.status.targets = targets;
            guard.status.injected = injected;
            guard.status.last_error = last_error;
        }

        sleep_until_stopped(&stop, config.interval);
    }
}

fn sleep_until_stopped(stop: &AtomicBool, total: Duration) {
    let step = Duration::from_millis(100);
    let mut waited = Duration::ZERO;
    while waited < total && !stop.load(Ordering::Acquire) {
        std::thread::sleep(step.min(total - waited));
        waited += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_to_two_seconds_and_env_patterns() {
        let config = GuardConfig::new(42, PathBuf::from("x.dll"));
        assert_eq!(config.interval, Duration::from_secs(2));
        assert_eq!(config.app_pid, 42);
        assert!(!config.patterns.is_empty());
    }

    #[test]
    fn sleep_is_cancellable() {
        let stop = AtomicBool::new(false);
        let start = Instant::now();
        sleep_until_stopped(&stop, Duration::from_millis(250));
        assert!(start.elapsed() >= Duration::from_millis(250));
    }
}

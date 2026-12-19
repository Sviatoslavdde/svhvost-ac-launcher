use crate::models::ServerEngine;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_LOG_LINES: usize = 1500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    System,
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub level: LogLevel,
    pub text: String,
}

pub struct ServerRunner {
    child: Option<Child>,
    started_at: Option<Instant>,
    pub logs: Arc<Mutex<VecDeque<LogEntry>>>,
    pid: Option<u32>,
}

impl Default for ServerRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerRunner {
    pub fn new() -> Self {
        Self {
            child: None,
            started_at: None,
            logs: Arc::new(Mutex::new(VecDeque::with_capacity(256))),
            pid: None,
        }
    }

    pub fn push_log(&self, level: LogLevel, msg: impl Into<String>) {
        if let Ok(mut guard) = self.logs.lock() {
            if guard.len() >= MAX_LOG_LINES {
                guard.pop_front();
            }
            guard.push_back(LogEntry {
                level,
                text: msg.into(),
            });
        }
    }

    pub fn clear_logs(&self) {
        if let Ok(mut guard) = self.logs.lock() {
            guard.clear();
        }
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.push_log(
                        LogLevel::System,
                        format!("Server process exited (exit code: {}).", status),
                    );
                    self.child = None;
                    self.started_at = None;
                    self.pid = None;
                    false
                }
                Ok(None) => true,
                Err(_) => {
                    self.child = None;
                    self.started_at = None;
                    self.pid = None;
                    false
                }
            }
        } else {
            false
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn uptime_str(&self) -> String {
        if let Some(start) = self.started_at {
            let secs = start.elapsed().as_secs();
            let h = secs / 3600;
            let m = (secs % 3600) / 60;
            let s = secs % 60;
            format!("{:02}:{:02}:{:02}", h, m, s)
        } else {
            "--:--:--".to_string()
        }
    }

    pub fn start(
        &mut self,
        server_dir: &Path,
        engine: ServerEngine,
        affinity_mask: Option<usize>,
        below_normal_priority: bool,
    ) -> Result<(), String> {
        if self.is_running() {
            return Err("Server is already running.".to_string());
        }

        let exe_path = server_dir.join(engine.exe_name());
        if !exe_path.is_file() {
            return Err(format!(
                "Could not find {} in {}.\nSelect the folder containing {} (or switch server engine).",
                engine.exe_name(),
                server_dir.display(),
                engine.exe_name()
            ));
        }

        let mut cmd = Command::new(&exe_path);
        cmd.current_dir(server_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to launch {}: {}", exe_path.display(), e))?;

        let pid = child.id();
        self.pid = Some(pid);
        self.started_at = Some(Instant::now());
        self.push_log(
            LogLevel::System,
            format!(
                "Started {} (PID: {}) in {}",
                engine.exe_name(),
                pid,
                server_dir.display()
            ),
        );

        if affinity_mask.is_some() || below_normal_priority {
            match crate::hardware::apply_process_optimization(
                pid,
                affinity_mask,
                below_normal_priority,
            ) {
                Ok(notes) if !notes.is_empty() => {
                    self.push_log(
                        LogLevel::System,
                        format!("CPU optimization applied: {}", notes.join(", ")),
                    );
                }
                Ok(_) => {}
                Err(err) => {
                    self.push_log(LogLevel::Warn, err);
                }
            }
        }

        if let Some(stdout) = child.stdout.take() {
            let logs = Arc::clone(&self.logs);
            thread::spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    let lower = line.to_lowercase();
                    let level = if lower.contains("error") || lower.contains("err]") || lower.contains("fatal") {
                        LogLevel::Error
                    } else if lower.contains("warn") || lower.contains("wrn]") {
                        LogLevel::Warn
                    } else {
                        LogLevel::Info
                    };
                    if let Ok(mut guard) = logs.lock() {
                        if guard.len() >= MAX_LOG_LINES {
                            guard.pop_front();
                        }
                        guard.push_back(LogEntry { level, text: line });
                    }
                }
            });
        }

        if let Some(stderr) = child.stderr.take() {
            let logs = Arc::clone(&self.logs);
            thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    if let Ok(mut guard) = logs.lock() {
                        if guard.len() >= MAX_LOG_LINES {
                            guard.pop_front();
                        }
                        guard.push_back(LogEntry {
                            level: LogLevel::Error,
                            text: line,
                        });
                    }
                }
            });
        }

        self.child = Some(child);
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            self.push_log(LogLevel::System, "Server stopped by user.");
        }
        self.started_at = None;
        self.pid = None;
    }
}

impl Drop for ServerRunner {
    fn drop(&mut self) {
        self.stop();
    }
}

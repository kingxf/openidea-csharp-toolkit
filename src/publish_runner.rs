//! Sequential dotnet jobs for publishing and future build actions.
use crate::solution;
use openidea_plugin::{
    Error, Event, Invocation, Project,
    host::{self, Child, Command},
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const POLL_MS: u32 = 250;
const TIMEOUT: Duration = Duration::from_secs(900);
const LOG_LIMIT: usize = 32_000;

#[derive(Default)]
pub struct Runner {
    job: Option<Job>,
    next_id: u64,
    pub feedback: String,
}
struct Job {
    root: String,
    timer: String,
    child: Child,
    pending: VecDeque<Vec<String>>,
    environment: Vec<(String, String)>,
    current: usize,
    total: usize,
    started: Instant,
}

fn launch(project: &Project, args: Vec<String>, env: &[(String, String)]) -> Result<Child, Error> {
    let mut command = Command::new("dotnet").args(args);
    for (name, value) in env {
        command = command.env(name, value);
    }
    let child = host::start_stream(&command, Some(project), None)?;
    child.close_stdin()?;
    Ok(child)
}

impl Runner {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn belongs_to(&self, root: &str) -> bool {
        self.job.as_ref().is_some_and(|job| job.root == root)
    }
    pub fn start(
        &mut self,
        project: &Project,
        commands: Vec<Vec<String>>,
        environment: Vec<(String, String)>,
    ) -> Result<(), Error> {
        if self.busy() {
            return Err("A publish operation is already running.".into());
        }
        let root = solution::resolve("", &project.root()?);
        let total = commands.len();
        let mut pending = VecDeque::from(commands);
        let args = pending.pop_front().ok_or("No commands to run.")?;
        self.next_id += 1;
        let timer = format!("publish-job-{}", self.next_id);
        let child = launch(project, args.clone(), &environment)?;
        host::schedule(&timer, POLL_MS)?;
        self.feedback = format!("[1/{total}] dotnet {args:?}\n");
        self.job = Some(Job {
            root,
            timer,
            child,
            pending,
            environment,
            current: 1,
            total,
            started: Instant::now(),
        });
        Ok(())
    }
    fn append(&mut self, text: &str) {
        self.feedback.push_str(text);
        if self.feedback.len() > LOG_LIMIT {
            let mut boundary = self.feedback.len() - LOG_LIMIT;
            while !self.feedback.is_char_boundary(boundary) {
                boundary += 1;
            }
            self.feedback.drain(..boundary);
        }
    }
    pub fn cancel(&mut self, root: &str) -> Result<(), Error> {
        if !self.belongs_to(root) {
            return Err("No publish job is running in this workspace.".into());
        }
        let job = self.job.take().unwrap();
        host::cancel_schedule(&job.timer);
        let result = job.child.kill();
        self.append(if result.is_ok() {
            "\nCancelled. Pending steps will not run.\n"
        } else {
            "\nUnable to confirm cancellation; pending steps will not run.\n"
        });
        result
    }
    pub fn event(&mut self, event: &Event, ctx: &Invocation) -> bool {
        let Some(job) = &self.job else {
            return false;
        };
        if let Event::ProjectClosed(root) = event {
            if job.root == solution::resolve("", root) {
                let _ = self.cancel(&job.root.clone());
                return true;
            }
            return false;
        }
        if !matches!(event, Event::Timer(id) if id == &job.timer) {
            return false;
        }
        let mut job = self.job.take().unwrap();
        let outcome: Result<bool, Error> = (|| {
            let project = ctx
                .project()
                .ok_or("Publish workspace is no longer open.")?;
            if solution::resolve("", &project.root()?) != job.root {
                return Err("Publish workspace changed.".into());
            }
            if job.started.elapsed() > TIMEOUT {
                return Err("Publish step timed out after 15 minutes.".into());
            }
            let chunk = job.child.poll(128 * 1024)?;
            // Environment values may appear in tool output. Do not persist logs, and redact explicit supplied values.
            let redact = |mut text: String| {
                for (_, value) in &job.environment {
                    if !value.is_empty() {
                        text = text.replace(value, "[redacted]");
                    }
                }
                text
            };
            self.append(&redact(chunk.stdout));
            self.append(&redact(chunk.stderr));
            match chunk.status {
                None => (),
                Some(0) if job.pending.is_empty() => {
                    self.append("\nPublish completed successfully.\n");
                    return Ok(false);
                }
                Some(0) => {
                    let args = job.pending.pop_front().unwrap();
                    job.current += 1;
                    self.append(&format!(
                        "\n[{}/{}] dotnet {args:?}\n",
                        job.current, job.total
                    ));
                    job.child = launch(&project, args, &job.environment)?;
                    job.started = Instant::now();
                }
                Some(code) => {
                    return Err(format!(
                        "dotnet exited with code {code}; remaining steps skipped."
                    )
                    .into());
                }
            }
            host::schedule(&job.timer, POLL_MS)?;
            Ok(true)
        })();
        match outcome {
            Ok(true) => self.job = Some(job),
            Ok(false) => (),
            Err(err) => {
                let _ = job.child.kill();
                host::cancel_schedule(&job.timer);
                self.append(&format!("\nPublish stopped: {err}\n"));
            }
        }
        true
    }
}

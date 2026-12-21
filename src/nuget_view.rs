//! OpenIDEA adapter for package reports and previewed, cancellable updates.
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

use openidea_plugin::{
    Error, Event, Invocation, Project,
    host::{self, Child, Command},
    views::{Body, Button, Field, FieldValue, ListItem, View, ViewEvent},
};

use crate::{
    choices, entry_path,
    nuget::{self, Change, Mode, Package},
    nuget_edit::exact_version,
    nuget_transaction::{self as transaction, Batch},
    solution,
};

pub(crate) const VIEW: &str = "nuget";
const POLL_MS: u32 = 250;
const MAX_CAPTURE: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(180);
const MODES: [Mode; 5] = [
    Mode::Installed,
    Mode::Outdated,
    Mode::Vulnerable,
    Mode::Deprecated,
    Mode::Search,
];

#[derive(Default)]
pub(crate) struct Manager {
    scopes: BTreeMap<String, Scope>,
    job: Option<Job>,
    next_id: u64,
}

#[derive(Default)]
struct Scope {
    target: String,
    mode: Mode,
    query: String,
    source: String,
    prerelease: bool,
    patch_only: bool,
    options: bool,
    packages: Option<Vec<Package>>,
    selected: BTreeSet<usize>,
    preview: Option<(Batch, Vec<Change>)>,
    feedback: String,
}

enum Work {
    Version,
    List,
    Search,
    Restore(Batch),
}
struct Job {
    root: String,
    timer: String,
    child: Child,
    started: Instant,
    stdout: String,
    stderr: String,
    work: Work,
}

impl Scope {
    fn invalidate(&mut self) {
        self.packages = None;
        self.selected.clear();
        self.preview = None;
        self.feedback.clear();
    }

    fn options_view(&self) -> View {
        let modes = MODES.map(Mode::label);
        View::new(Body::Form(vec![
            Field::new(
                "target",
                "Solution or project path (relative to workspace)",
                FieldValue::Text(self.target.clone()),
            ),
            choices("mode", "Package report", &modes, self.mode.label()),
            Field::new(
                "query",
                "Search term (Search results only)",
                FieldValue::Text(self.query.clone()),
            ),
            Field::new(
                "source",
                "Source URL or path (Outdated / Search results; blank = configured feeds)",
                FieldValue::Text(self.source.clone()),
            ),
            Field::new(
                "prerelease",
                "Include prerelease versions (Outdated / Search results)",
                FieldValue::Checkbox(self.prerelease),
            ),
            Field::new(
                "patch",
                "Limit upgrades to the same major and minor version",
                FieldValue::Checkbox(self.patch_only),
            ),
        ]))
    }

    fn report_view(&self) -> View {
        let Some(packages) = &self.packages else {
            return View::message(
                "Choose a project or solution and scan its packages. Restore the scope first if NuGet assets are missing.",
            );
        };
        if packages.is_empty() {
            return View::message("The report returned no packages.");
        }
        View::new(Body::List(
            packages
                .iter()
                .enumerate()
                .map(|(index, package)| {
                    let selected = if self.selected.contains(&index) {
                        "[✓] "
                    } else if eligible(package, self.prerelease) && self.mode == Mode::Outdated {
                        "[ ] "
                    } else {
                        ""
                    };
                    let mut details = if self.mode == Mode::Search {
                        format!("{} · {} downloads", package.source, package.downloads)
                    } else {
                        let relationship = if package.transitive {
                            "transitive"
                        } else {
                            "direct"
                        };
                        format!(
                            "{} · {} · {relationship}",
                            package.project, package.framework
                        )
                    };
                    if !package.warnings.is_empty() {
                        details.push_str(&format!(" · {}", package.warnings.join("; ")));
                    }
                    if !package.alternative.is_empty() {
                        details.push_str(&format!(" · Alternative: {}", package.alternative));
                    }
                    let version = match (package.resolved.as_str(), package.latest.as_str()) {
                        (current, "") => current.to_owned(),
                        ("", latest) => latest.to_owned(),
                        (current, latest) => format!("{current} → {latest}"),
                    };
                    ListItem::new(
                        &index.to_string(),
                        &format!("{selected}{}  {version}", package.id),
                    )
                    .detail(&details)
                })
                .collect(),
        ))
    }
}

fn eligible(package: &Package, prerelease: bool) -> bool {
    !package.transitive
        && exact_version(&package.requested)
        && exact_version(&package.latest)
        && package.requested != package.latest
        && (prerelease
            || !package
                .latest
                .split('+')
                .next()
                .unwrap_or_default()
                .contains('-'))
}

fn plan(
    root: &str,
    packages: &[Package],
    picks: &BTreeSet<usize>,
    all: bool,
    prerelease: bool,
) -> Result<Vec<Change>, Error> {
    let key = |p: &Package| {
        (
            solution::resolve(root, &p.project),
            p.id.to_ascii_lowercase(),
        )
    };
    let groups = packages
        .iter()
        .enumerate()
        .filter(|(index, p)| (all || picks.contains(index)) && eligible(p, prerelease))
        .map(|(_, p)| key(p))
        .collect::<BTreeSet<_>>();
    let mut changes = BTreeMap::<_, Change>::new();
    for p in packages.iter().filter(|p| !p.transitive) {
        let identity = key(p);
        if !groups.contains(&identity) {
            continue;
        }
        if !eligible(p, prerelease) {
            return Err(format!(
                "{} has different upgrade availability across target frameworks.",
                p.id
            )
            .into());
        }
        let change = Change {
            project: identity.0.clone(),
            id: p.id.clone(),
            before: p.requested.clone(),
            after: p.latest.clone(),
        };
        if let Some(other) = changes.get(&identity) {
            if other.before != change.before || other.after != change.after {
                return Err(format!("{} has different versions across target frameworks. Choose the version manually.", p.id).into());
            }
        } else {
            changes.insert(identity, change);
        }
    }
    if changes.is_empty() {
        return Err("No eligible direct PackageReference upgrades selected.".into());
    }
    Ok(changes.into_values().collect())
}

impl Manager {
    pub fn open(&mut self, root: &str, target: Option<&str>) {
        if self.job.as_ref().is_some_and(|job| job.root == root) {
            return;
        }
        let scope = self.scopes.entry(root.into()).or_default();
        if let Some(target) = target {
            let target = solution::resolve(root, target);
            if scope.target != target {
                scope.target = target;
                scope.invalidate();
                scope.options = true;
            }
        }
    }

    fn scope(&mut self, project: &Project) -> Result<(String, &mut Scope), Error> {
        let root = solution::resolve("", &project.root()?);
        let scope = self.scopes.entry(root.clone()).or_default();
        if scope.target.is_empty() {
            let mut entries = BTreeSet::new();
            for ext in solution::EXTENSIONS {
                entries.extend(
                    project
                        .find_files(&format!("**/*.{ext}"), 2)?
                        .into_iter()
                        .map(|p| solution::resolve(&root, &p)),
                );
            }
            let solutions = entries
                .iter()
                .filter(|path| solution::is_solution(path))
                .collect::<Vec<_>>();
            let default = if solutions.len() == 1 {
                Some(solutions[0])
            } else if entries.len() == 1 {
                entries.first()
            } else {
                None
            };
            scope.target = default.cloned().unwrap_or_default();
        }
        Ok((root, scope))
    }

    pub fn render(&mut self, ctx: &Invocation) -> Result<View, Error> {
        let Some(project) = ctx.project() else {
            return Ok(View::message("Open a .NET workspace to manage packages."));
        };
        let root = solution::resolve("", &project.root()?);
        if let Some(job) = &self.job {
            let view = if job.root == root {
                View::message(match job.work {
                    Work::Restore(_) => {
                        "Restoring package changes in locked mode. Cancel to stop and roll back."
                    }
                    _ => "Reading NuGet packages…",
                })
                .button(Button::new("cancel", "Cancel").icon("stop"))
            } else {
                View::message("A NuGet operation is running in another workspace.")
            };
            return Ok(view);
        }
        let (_, scope) = self.scope(&project)?;
        let pending = transaction::pending()?;
        if let Some((_, changes)) = &scope.preview {
            return Ok(View::new(Body::List(
                changes
                    .iter()
                    .enumerate()
                    .map(|(i, change)| {
                        ListItem::new(
                            &i.to_string(),
                            &format!("{}  {} → {}", change.id, change.before, change.after),
                        )
                        .detail(&change.project)
                    })
                    .collect(),
            ))
            .button(
                Button::new("apply", "Apply and restore")
                    .icon("run")
                    .enabled(!pending),
            )
            .button(Button::new("back", "Back"))
            .status(if scope.feedback.is_empty() {
                "Review these project changes before applying."
            } else {
                &scope.feedback
            }));
        }
        let can_upgrade = !pending
            && scope.mode == Mode::Outdated
            && !scope.options
            && scope
                .packages
                .as_ref()
                .is_some_and(|p| p.iter().any(|p| eligible(p, scope.prerelease)));
        let mut view = if scope.options || (scope.target.is_empty() && scope.packages.is_none()) {
            scope.options_view()
        } else {
            scope.report_view()
        };
        view = view
            .button(Button::new("scan", "Scan").icon("refresh"))
            .button(
                Button::new("options", if scope.options { "Results" } else { "Options" })
                    .icon("settings"),
            )
            .button(
                Button::new("preview", "Preview selected")
                    .enabled(can_upgrade && !scope.selected.is_empty()),
            )
            .button(Button::new("all", "Preview all upgrades").enabled(can_upgrade));
        if pending {
            view = view.button(Button::new("recover", "Recover pending update"));
        }
        if !scope.feedback.is_empty() {
            // Status is a single line in the host; keep diagnostics readable in a message view.
            if scope.packages.is_none() && !scope.options {
                view.body = Body::Message(scope.feedback.clone());
            }
            return Ok(view.status(scope.feedback.lines().next().unwrap_or_default()));
        }
        Ok(view.status(&format!(
            "{} · {} · {} selected (double-click a package to toggle)",
            scope.mode.label(),
            scope.target,
            scope.selected.len()
        )))
    }

    pub fn handle(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        let project = ctx
            .project()
            .ok_or("Open a .NET workspace to manage packages.")?;
        let root = solution::resolve("", &project.root()?);
        if let Some(job) = &self.job {
            if job.root == root && event == ViewEvent::Button("cancel".into()) {
                host::cancel_schedule(&job.timer);
                let job = self.job.take().unwrap();
                let reason = match job.child.kill() {
                    Ok(()) => "NuGet operation cancelled.".into(),
                    Err(e) => format!("Could not confirm process cancellation: {e}"),
                };
                // The resource must be dropped before attempting recovery.
                drop(job.child);
                let feedback = failure(job.work, &project, &reason);
                self.scopes.entry(root).or_default().feedback = feedback;
                host::refresh_view(VIEW);
            }
            return Ok(());
        }
        let result = self.handle_idle(event, &project);
        if let Err(error) = &result {
            self.scopes.entry(root).or_default().feedback = error.to_string();
        }
        host::refresh_view(VIEW);
        result
    }

    fn handle_idle(&mut self, event: ViewEvent, project: &Project) -> Result<(), Error> {
        let (root, scope) = self.scope(project)?;
        match event {
            ViewEvent::Field(key, value) if scope.options || scope.target.is_empty() => {
                scope.invalidate();
                scope.options = true;
                match key.as_str() {
                    "target" => scope.target = value,
                    "mode" => {
                        if let Some(mode) = MODES.into_iter().find(|mode| mode.label() == value) {
                            scope.mode = mode;
                        }
                    }
                    "query" => scope.query = value,
                    "source" => scope.source = value,
                    "prerelease" => scope.prerelease = value == "true",
                    "patch" => scope.patch_only = value == "true",
                    _ => (),
                }
            }
            ViewEvent::Activate(key)
                if !scope.options && scope.preview.is_none() && scope.mode == Mode::Outdated =>
            {
                if let Ok(index) = key.parse::<usize>()
                    && scope
                        .packages
                        .as_ref()
                        .and_then(|p| p.get(index))
                        .is_some_and(|p| eligible(p, scope.prerelease))
                    && !scope.selected.remove(&index)
                {
                    scope.selected.insert(index);
                }
            }
            ViewEvent::Button(id) => match id.as_str() {
                "options" if scope.preview.is_none() => scope.options = !scope.options,
                "back" => {
                    scope.preview = None;
                    scope.feedback.clear();
                }
                "scan" if scope.preview.is_none() => {
                    scope.invalidate();
                    let (work, args) = if scope.mode == Mode::Search {
                        if !scope.target.trim().is_empty() {
                            validate_target(project, &root, &scope.target)?;
                        }
                        (
                            Work::Search,
                            nuget::search_arguments(
                                &scope.query,
                                Some(scope.source.trim()),
                                scope.prerelease,
                            )?,
                        )
                    } else {
                        scope.target = validate_target(project, &root, &scope.target)?;
                        (Work::Version, vec!["--version".into()])
                    };
                    scope.options = false;
                    self.start(&root, project, work, args)?;
                }
                "preview" | "all"
                    if scope.mode == Mode::Outdated
                        && !scope.options
                        && scope.preview.is_none() =>
                {
                    if transaction::pending()? {
                        return Err("Recover the previous update first.".into());
                    }
                    let packages = scope
                        .packages
                        .as_deref()
                        .ok_or("Scan for outdated packages first.")?;
                    let changes = plan(
                        &root,
                        packages,
                        &scope.selected,
                        id == "all",
                        scope.prerelease,
                    )?;
                    let batch = Batch::preview(project, &scope.target, &changes)?;
                    scope.preview = Some((batch, changes));
                    scope.feedback.clear();
                }
                "apply" => {
                    let (batch, changes) = scope
                        .preview
                        .take()
                        .ok_or("Preview package changes before applying.")?;
                    if let Err(error) = batch.begin(project) {
                        scope.preview = Some((batch, changes));
                        return Err(error);
                    }
                    scope.invalidate();
                    let args = batch.restore_args();
                    self.start(&root, project, Work::Restore(batch), args)?;
                }
                "recover" => {
                    if transaction::recover(project)? {
                        scope.invalidate();
                        scope.feedback = "Original project files restored. Run Restore to refresh generated assets.".into();
                    }
                }
                _ => (),
            },
            _ => (),
        }
        Ok(())
    }

    fn start(
        &mut self,
        root: &str,
        project: &Project,
        work: Work,
        args: Vec<String>,
    ) -> Result<(), Error> {
        self.next_id += 1;
        let timer = format!("nuget-job-{}", self.next_id);
        let command = Command::new("dotnet").args(args);
        let launch = (|| {
            let child = host::start_stream(&command, Some(project), None)?;
            child.close_stdin()?;
            host::schedule(&timer, POLL_MS)?;
            Ok::<_, Error>(child)
        })();
        let child = match launch {
            Ok(child) => child,
            Err(e) => {
                return match work {
                    Work::Restore(batch) => Err(batch.fail(project, &e.to_string())),
                    _ => Err(e),
                };
            }
        };
        self.job = Some(Job {
            root: root.into(),
            timer,
            child,
            started: Instant::now(),
            stdout: String::new(),
            stderr: String::new(),
            work,
        });
        Ok(())
    }

    pub fn handle_event(&mut self, event: &Event, ctx: &Invocation) {
        if let Event::ProjectClosed(root) = event {
            let root = solution::resolve("", root);
            if let Some(job) = &self.job
                && root == job.root
            {
                host::cancel_schedule(&job.timer);
                self.job = None; // host drops the child; the journal remains recoverable on reopen
            }
            self.scopes.remove(&root);
            return;
        }
        let Some(job) = &self.job else {
            return;
        };
        if !matches!(event, Event::Timer(id) if *id == job.timer) {
            return;
        }
        let Some(project) = ctx.project() else {
            self.job = None;
            return;
        };
        let Ok(raw_root) = project.root() else {
            self.job = None;
            return;
        };
        let root = solution::resolve("", &raw_root);
        if job.root != root {
            self.job = None;
            return;
        }
        let job = self.job.take().unwrap();
        if let Err(e) = self.poll(job, &project) {
            self.scopes.entry(root).or_default().feedback = e.to_string();
        }
        host::refresh_view(VIEW);
    }

    fn poll(&mut self, mut job: Job, project: &Project) -> Result<(), Error> {
        let outcome = read_job(&mut job);
        match outcome {
            Ok(None) => {
                self.job = Some(job);
                return Ok(());
            }
            Err(e) => {
                let _ = job.child.kill();
                drop(job.child);
                return Err(failure(job.work, project, &e.to_string()).into());
            }
            Ok(Some(())) => (),
        }
        let scope = self.scopes.entry(job.root.clone()).or_default();
        match job.work {
            Work::Version => {
                let major = job
                    .stdout
                    .trim()
                    .split('.')
                    .next()
                    .and_then(|n| n.parse::<u32>().ok())
                    .ok_or("Could not identify .NET SDK version.")?;
                let mut args = nuget::list_arguments(&scope.target, major, scope.mode);
                if scope.mode == Mode::Outdated {
                    if !scope.source.trim().is_empty() {
                        args.extend(["--source".into(), scope.source.trim().into()]);
                    }
                    if scope.prerelease {
                        args.push("--include-prerelease".into());
                    }
                    if scope.patch_only {
                        args.push("--highest-patch".into());
                    }
                }
                self.start(&job.root, project, Work::List, args)?;
            }
            Work::List | Work::Search => {
                let packages = if scope.mode == Mode::Search {
                    nuget::parse_search(&job.stdout)?
                } else {
                    nuget::parse_list(&job.stdout, scope.mode)?
                };
                scope.packages = Some(packages);
                scope.feedback.clear();
            }
            Work::Restore(batch) => {
                batch.finish(project).map_err(|error| format!("Could not finalize the update; backup retained. Review the project files before recovering. {error}"))?;
                scope.feedback =
                    "Package changes applied and restored. Scan to refresh the report.".into();
            }
        }
        Ok(())
    }
}

fn validate_target(project: &Project, root: &str, target: &str) -> Result<String, Error> {
    let path = solution::resolve(root, target.trim());
    if !entry_path(&path) || !project.exists(&path)? {
        return Err("Choose an existing .NET solution or project in this workspace.".into());
    }
    Ok(path)
}

fn read_job(job: &mut Job) -> Result<Option<()>, Error> {
    if job.started.elapsed() > TIMEOUT {
        return Err("NuGet operation timed out after three minutes.".into());
    }
    let chunk = job.child.poll(128 * 1024)?;
    job.stdout.push_str(&chunk.stdout);
    job.stderr.push_str(&chunk.stderr);
    if job.stdout.len() > MAX_CAPTURE || job.stderr.len() > MAX_CAPTURE {
        return Err("The NuGet report exceeded 8 MiB. Scan individual projects instead.".into());
    }
    match chunk.status {
        None => { host::schedule(&job.timer, POLL_MS)?; Ok(None) }
        Some(0) => Ok(Some(())),
        Some(code) => Err(format!("dotnet exited with {code}. Restore the selected scope first if assets are missing.\n{}\n{}",
            job.stderr.chars().take(4000).collect::<String>(), job.stdout.chars().take(4000).collect::<String>()).into()),
    }
}

fn failure(work: Work, project: &Project, reason: &str) -> String {
    match work {
        Work::Restore(batch) => batch.fail(project, reason).to_string(),
        _ => reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    fn package(id: &str, version: &str) -> Package {
        Package {
            id: id.into(),
            project: "App.csproj".into(),
            framework: "net10.0".into(),
            requested: "1.0.0".into(),
            resolved: "1.0.0".into(),
            latest: version.into(),
            ..Default::default()
        }
    }

    #[test]
    fn plan_excludes_prerelease_and_conflicting_frameworks() {
        let mut second = package("Library", "1.2.0");
        second.framework = "net8.0".into();
        let selected = BTreeSet::from([0]);
        let reports = [package("library", "1.1.0"), second];
        assert!(plan("/project", &reports, &selected, false, false).is_err());
        let reports = [
            package("Stable", "1.1.0"),
            package("Preview", "2.0.0-preview.1"),
        ];
        assert_eq!(
            plan("/project", &reports, &selected, true, false).unwrap()[0].id,
            "Stable"
        );
        assert_eq!(
            plan("/project", &reports, &selected, true, true)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn view_requires_preview_then_cancel_rolls_back() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "storage",
            "process:dotnet",
        ]);
        let before = "<Project><ItemGroup><PackageReference Include='A' Version='1.0.0'/><PackageReference Include='B' Version='1.0.0'/></ItemGroup></Project>";
        host.add_file("App.csproj", before);
        let ctx = host.invocation();
        let project = ctx.project().unwrap();
        let mut manager = Manager::default();
        manager.scopes.insert(
            "/project".into(),
            Scope {
                target: "/project/App.csproj".into(),
                mode: Mode::Outdated,
                packages: Some(vec![package("A", "1.1.0"), package("B", "1.2.0")]),
                ..Default::default()
            },
        );
        let button = |id: &str| ViewEvent::Button(id.into());
        assert!(manager.handle(button("apply"), &ctx).is_err());
        manager
            .handle(ViewEvent::Activate("0".into()), &ctx)
            .unwrap();
        manager.handle(button("preview"), &ctx).unwrap();
        let View {
            body: Body::List(rows),
            ..
        } = manager.render(&ctx).unwrap()
        else {
            panic!("expected preview")
        };
        assert_eq!(rows.len(), 1);
        manager.handle(button("back"), &ctx).unwrap();
        manager.handle(button("all"), &ctx).unwrap();
        let View {
            body: Body::List(rows),
            ..
        } = manager.render(&ctx).unwrap()
        else {
            panic!("expected preview")
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(project.read_file("App.csproj").unwrap(), before);
        manager.handle(button("apply"), &ctx).unwrap();
        assert_eq!(host.timers().len(), 1);
        assert!(project.read_file("App.csproj").unwrap().contains("1.2.0"));
        manager.handle(button("cancel"), &ctx).unwrap();
        assert_eq!(project.read_file("App.csproj").unwrap(), before);
        assert!(host.timers().is_empty());
        assert!(!transaction::pending().unwrap());
    }
}

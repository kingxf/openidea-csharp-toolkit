mod environment;
mod navigation;
mod nuget;
mod nuget_edit;
mod nuget_transaction;
mod nuget_view;
pub mod publish;
mod publish_profile;
mod publish_runner;
mod publish_view;
pub mod solution;
mod source_tree;

use openidea_plugin::{
    Context, Error, Event, FileDialog, FileFilter, Invocation, Plugin,
    details::ProcessLog,
    host,
    views::{Body, Button, Field, FieldValue, TreeItem, View, ViewEvent, Viewport, Views},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Toolkit {
    expanded: BTreeSet<String>,
    entries: BTreeMap<String, String>,
    publish: publish_view::Manager,
    environment: environment::Manager,
    nuget: nuget_view::Manager,
}

const VIEW: &str = "solution";
const PUBLISH_VIEW: &str = publish_view::VIEW;
const STARTUP_PROJECTS: &str = "startup-projects";
const ENTRY_GLOBS: [&str; 5] = [
    "**/*.sln",
    "**/*.slnx",
    "**/*.csproj",
    "**/*.fsproj",
    "**/*.vbproj",
];

fn choices(key: &str, label: &str, options: &[&str], selected: &str) -> Field {
    Field::new(
        key,
        label,
        FieldValue::Choice(
            options.iter().map(|s| (*s).into()).collect(),
            selected.into(),
        ),
    )
}

fn entry_path(path: &str) -> bool {
    solution::is_solution(path) || solution::is_project(path)
}

fn node_path(key: &str) -> Option<&str> {
    let (kind, payload) = key.split_once(':')?;
    match kind {
        "solution" => Some(payload),
        "project" | "file" => payload.split_once(':').map(|(_, path)| path),
        _ => None,
    }
}

impl Toolkit {
    fn open_entry(&mut self, selected: Option<String>, ctx: &Invocation) -> Result<(), Error> {
        let chosen = match selected.filter(|path| entry_path(path)) {
            Some(path) => path,
            None => {
                let options = FileDialog {
                    filters: vec![FileFilter {
                        name: ".NET solutions and projects".into(),
                        extensions: solution::EXTENSIONS
                            .iter()
                            .map(|ext| (*ext).into())
                            .collect(),
                    }],
                    ..Default::default()
                };
                let Some(path) = host::pick_file("Open .NET Solution or Project", &options)? else {
                    return Ok(());
                };
                path
            }
        };
        if !entry_path(&chosen) {
            return Err("Choose a .NET solution or project file.".into());
        }
        let chosen = solution::resolve("", &chosen);
        if let Some(project) = ctx.project()
            && project.read_file(&chosen).is_ok()
        {
            self.entries
                .insert(solution::resolve("", &project.root()?), chosen);
            host::refresh_view(VIEW);
            return host::reveal_view(VIEW);
        }
        let root = solution::parent(&chosen).to_owned();
        host::open_project(&root, false)?;
        self.entries.insert(root, chosen);
        Ok(())
    }
}

impl Plugin for Toolkit {
    fn activate(&mut self, _: &Context) -> Result<(), Error> {
        host::subscribe(openidea_plugin::EventKind::ProjectClosed)?;
        host::subscribe_paths("file-opened", &ENTRY_GLOBS)
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        for event in events {
            self.nuget.handle_event(event, ctx);
            self.publish.handle_event(event, ctx);
        }
        let Some(path) = events.iter().rev().find_map(|event| match event {
            Event::FileOpened(path) if entry_path(path) => Some(path.as_str()),
            _ => None,
        }) else {
            return;
        };
        let Some(project) = ctx.project() else {
            return;
        };
        let Ok(root) = project.root() else {
            return;
        };
        let path = solution::resolve(&root, path);
        if project.read_file(&path).is_ok() {
            self.entries.insert(solution::resolve("", &root), path);
            host::refresh_view(VIEW);
            let _ = host::reveal_view(VIEW);
        }
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        if id == "environment.habits" {
            host::reveal_view(environment::VIEW)?;
            host::refresh_view(environment::VIEW);
            return Ok(None);
        }
        if id.starts_with("navigate.") {
            return navigation::run(id, ctx);
        }
        let selected = arg.and_then(node_path).map(str::to_owned).or_else(|| {
            ctx.selected_paths()
                .into_iter()
                .find(|path| entry_path(path))
        });
        if id == "solution.open" {
            self.open_entry(selected, ctx)?;
            return Ok(None);
        }
        if id == "solution.publish" {
            let project = ctx
                .project()
                .ok_or("Open a .NET workspace before publishing.")?;
            self.publish.open(
                &solution::resolve("", &project.root()?),
                selected
                    .as_deref()
                    .filter(|path| solution::is_project(path)),
            );
            host::reveal_view(PUBLISH_VIEW)?;
            host::refresh_view(PUBLISH_VIEW);
            return Ok(None);
        }
        let Some(project) = ctx.project() else {
            return Err("Open a project before using .NET tools".into());
        };
        let root = solution::resolve("", &project.root()?);
        if id == "solution.nuget" {
            let target = selected.or_else(|| self.entries.get(&root).cloned());
            self.nuget.open(&root, target.as_deref());
            host::reveal_view(nuget_view::VIEW)?;
            host::refresh_view(nuget_view::VIEW);
            return Ok(None);
        }
        if matches!(id, "project.set-startup" | "project.run-startup") {
            let mut startups: BTreeMap<String, String> = match host::storage::get(STARTUP_PROJECTS)?
            {
                Some(json) => serde_json::from_str(&json).map_err(|e| e.to_string())?,
                None => BTreeMap::new(),
            };
            let target = if id == "project.set-startup" {
                selected.ok_or("Select a project in the .NET Solution tree.")?
            } else {
                startups
                    .get(&root)
                    .cloned()
                    .ok_or("Set a startup project from the .NET Solution tree first.")?
            };
            let target = solution::resolve(&root, &target);
            if !solution::is_project(&target) || !project.exists(&target)? {
                return Err(
                    "The startup project must be an existing project in this workspace.".into(),
                );
            }
            if id == "project.set-startup" {
                startups.insert(root, target.clone());
                host::storage::set(
                    STARTUP_PROJECTS,
                    &serde_json::to_string(&startups).map_err(|e| e.to_string())?,
                )?;
                return Ok(Some(format!(
                    "Startup project: {}",
                    solution::name(&target)
                )));
            }
            host::open_log_tab(
                "csharp-startup",
                &format!("Run {}", solution::name(&target)),
                &ProcessLog::new("dotnet", &["run", "--project", &target]),
            )?;
            return Ok(None);
        }
        let target = selected
            .or_else(|| self.entries.get(&root).cloned())
            .unwrap_or(root);
        let (verb, extra) = match id {
            "solution.refresh" => {
                host::refresh_view("solution");
                return Ok(Some("Solution view refreshed".into()));
            }
            "project.open-folder" => {
                return Ok(Some(format!(
                    "Project location: {}",
                    solution::parent(&target)
                )));
            }
            "solution.build" => ("build", vec![]),
            "solution.clean" => ("clean", vec![]),
            "solution.rebuild" => ("build", vec!["--no-incremental".to_owned()]),
            "solution.restore" => ("restore", vec![]),
            _ => return Err(Error::NotFound(format!("command {id}"))),
        };
        let args = std::iter::once(verb.to_owned())
            .chain(std::iter::once(target.clone()))
            .chain(extra)
            .collect::<Vec<_>>();
        let borrowed = args.iter().map(String::as_str).collect::<Vec<_>>();
        host::open_log_tab(
            &format!("csharp-{id}"),
            &format!(".NET · {verb} · {}", solution::name(&target)),
            &ProcessLog::new("dotnet", &borrowed),
        )?;
        Ok(Some(format!(
            "Started `dotnet {verb}` for {}. Output is in the Run/Log window.",
            solution::name(&target)
        )))
    }
}

impl Views for Toolkit {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        ctx: &Invocation,
    ) -> Result<View, Error> {
        if view == environment::VIEW {
            return self.environment.render();
        }
        if view == nuget_view::VIEW {
            return self.nuget.render(ctx);
        }
        if view == PUBLISH_VIEW {
            let preferred = ctx
                .project()
                .and_then(|project| project.root().ok())
                .and_then(|root| self.entries.get(&solution::resolve("", &root)));
            return self.publish.render(ctx, preferred.map(String::as_str));
        }
        if view != VIEW {
            return Err(Error::NotFound(format!("view {view}")));
        }
        let Some(project) = ctx.project() else {
            return Ok(solution_toolbar(
                View::message("No .NET solution open."),
                false,
            ));
        };
        let root = solution::resolve("", &project.root()?);
        let files = if let Some(path) = self.entries.get(&root) {
            vec![path.clone()]
        } else {
            let mut files = BTreeSet::new();
            for glob in ENTRY_GLOBS {
                files.extend(
                    project
                        .find_files(glob, 1000)?
                        .into_iter()
                        .map(|path| solution::resolve(&root, &path)),
                );
            }
            files.into_iter().collect::<Vec<_>>()
        };
        let mut items = Vec::new();
        let mut solution_files = Vec::new();
        let mut covered = std::collections::BTreeSet::new();
        let mut slot = 0;
        for path in files.iter().filter(|path| solution::is_solution(path)) {
            let model = project
                .read_file(path)
                .map_err(|error| error.to_string())
                .and_then(|text| solution::load(path, &text));
            let key = format!("solution:{path}");
            let model = match model {
                Ok(model) => model,
                Err(error) => {
                    items.push(TreeItem::new(&key, solution::name(path)).detail(&error));
                    continue;
                }
            };
            items.push(
                TreeItem::new(&key, solution::name(path))
                    .icon("solution")
                    .expandable(true),
            );
            for entry in model.projects {
                covered.insert(entry.path.clone());
                let folder_key = folder_items(&mut items, &key, &entry.folders, &self.expanded);
                slot += 1;
                source_tree::append(
                    &mut items,
                    &project,
                    source_tree::ProjectNode {
                        path: &entry.path,
                        label: &entry.label,
                        parent: &folder_key,
                        slot,
                        expanded: self
                            .expanded
                            .contains(&format!("project:{slot}:{}", entry.path)),
                        expanded_nodes: &self.expanded,
                        dependencies: entry.dependencies,
                    },
                )?;
            }
            solution_files.push(path.clone());
        }
        let standalone = files
            .iter()
            .filter(|p| solution::is_project(p) && !covered.contains(*p))
            .collect::<Vec<_>>();
        if !standalone.is_empty() {
            let group = "projects:standalone";
            items.push(
                TreeItem::new(group, "Projects")
                    .icon("folder")
                    .expandable(true),
            );
            for path in &standalone {
                slot += 1;
                source_tree::append(
                    &mut items,
                    &project,
                    source_tree::ProjectNode {
                        path,
                        label: solution::name(path),
                        parent: group,
                        slot,
                        expanded: self.expanded.contains(&format!("project:{slot}:{path}")),
                        expanded_nodes: &self.expanded,
                        dependencies: BTreeSet::new(),
                    },
                )?;
            }
        }
        if items.is_empty() {
            return Ok(solution_toolbar(
                View::message("No .NET solutions or projects found."),
                false,
            ));
        }
        Ok(solution_toolbar(
            View::new(Body::Tree(items)),
            self.entries.contains_key(&root),
        )
        .status(&format!(
            "{} solution(s) | {} project(s)",
            solution_files.len(),
            covered.len() + standalone.len()
        )))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view == environment::VIEW {
            self.environment.handle(event)?;
            host::refresh_view(view);
            return Ok(());
        }
        if view == nuget_view::VIEW {
            return self.nuget.handle(event, ctx);
        }
        if view == PUBLISH_VIEW {
            return self.publish.handle(event, ctx);
        }
        if view != "solution" {
            return Ok(());
        }
        match event {
            ViewEvent::Button(id) if id == "refresh" => host::refresh_view(view),
            ViewEvent::Button(id) if id == "open" => self.open_entry(None, ctx)?,
            ViewEvent::Button(id) if id == "all" => {
                if let Some(project) = ctx.project() {
                    self.entries
                        .remove(&solution::resolve("", &project.root()?));
                }
                host::refresh_view(view);
            }
            ViewEvent::Expand(key) => {
                if self.expanded.insert(key) {
                    host::refresh_view(view);
                }
            }
            ViewEvent::Collapse(key) => {
                self.expanded.remove(&key);
                host::refresh_view(view);
            }
            ViewEvent::Activate(key) => {
                if let Some(path) = node_path(&key) {
                    host::open_editor(path, None)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn solution_toolbar(mut view: View, pinned: bool) -> View {
    view = view
        .button(Button::new("open", "Open .NET Solution or Project").icon("folder"))
        .button(Button::new("refresh", "Refresh").icon("refresh"));
    if pinned {
        view = view.button(Button::new("all", "Show All Workspace Projects"));
    }
    view
}

fn folder_items(
    items: &mut Vec<TreeItem>,
    solution: &str,
    folders: &[String],
    expanded: &BTreeSet<String>,
) -> String {
    let mut parent = solution.to_owned();
    for (depth, folder) in folders.iter().enumerate() {
        let key = format!("folder:{solution}:{}", folders[..=depth].join("/"));
        if !items.iter().any(|item| item.key == key) {
            items.push(
                TreeItem::new(&key, folder)
                    .parent(&parent)
                    .icon("folder")
                    .expandable(expanded.contains(&key)),
            );
        }
        parent = key;
    }
    parent
}

openidea_plugin::register_plugin!(Toolkit, views);

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::{mock::MockHost, views::Body};

    #[test]
    fn solution_view_renders_native_tree_for_slnx_and_projects() {
        let host = MockHost::install();
        host.add_file("/project/App.slnx", "<Solution><Folder Name=\"Services\"><Project Path=\"src/Api.csproj\"/></Folder></Solution>");
        host.add_file("/project/src/Api.csproj", "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>");
        let view = Toolkit::default()
            .render("solution", None, &host.invocation())
            .unwrap();
        let Body::Tree(items) = view.body else {
            panic!("expected solution tree");
        };
        assert!(
            items
                .iter()
                .any(|item| item.key == "solution:/project/App.slnx")
        );
        assert!(items.iter().any(|item| item.label == "Services"));
        assert!(
            items
                .iter()
                .any(|item| item.key == "project:1:/project/src/Api.csproj")
        );
    }

    #[test]
    fn expanding_a_project_shows_source_files_and_project_dependencies() {
        let host = MockHost::install();
        let solution = "<Solution><Project Path=\"src/Api.csproj\"><BuildDependency Project=\"src/Core.csproj\"/></Project></Solution>";
        host.add_file("/project/App.slnx", solution);
        host.add_file("/project/src/Api.csproj", "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup><ItemGroup><ProjectReference Include=\"Core.csproj\"/></ItemGroup></Project>");
        host.add_file("/project/src/Api.cs", "namespace Api;");
        host.add_file("/project/src/Core.csproj", "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>");
        let mut toolkit = Toolkit::default();
        toolkit
            .handle(
                "solution",
                ViewEvent::Expand("project:1:/project/src/Api.csproj".into()),
                &host.invocation(),
            )
            .unwrap();
        let view = toolkit
            .render("solution", None, &host.invocation())
            .unwrap();
        let Body::Tree(items) = view.body else {
            panic!("expected solution tree");
        };
        assert!(items.iter().any(|item| item.label == "Dependencies"));
        assert!(items.iter().any(|item| item.label == "Core.csproj"));
        assert!(
            items
                .iter()
                .any(|item| item.key == "file:1:/project/src/Api.cs")
        );
    }

    #[test]
    fn open_selection_requests_normal_host_project_open() {
        let host = MockHost::install();
        let result = Toolkit::default()
            .run_command(
                "solution.open",
                &host.invocation(),
                Some("solution:/repo/App.slnx"),
            )
            .unwrap();
        assert_eq!(result, None);
        assert_eq!(host.opened_projects(), [("/repo".into(), false)]);
    }

    #[test]
    fn startup_project_is_persisted_and_run_with_explicit_project_path() {
        let host =
            MockHost::install().with_capabilities(&["project.read", "storage", "process:dotnet"]);
        host.add_file("/project/src/My App.csproj", "<Project/>");
        Toolkit::default()
            .run_command(
                "project.set-startup",
                &host.invocation(),
                Some("project:1:/project/src/My App.csproj"),
            )
            .unwrap();
        Toolkit::default()
            .run_command("project.run-startup", &host.invocation(), None)
            .unwrap();
        assert_eq!(
            host.log_tabs()[0].log.args,
            ["run", "--project", "/project/src/My App.csproj"]
        );
        host.set_project_root(Some("/other"));
        assert!(
            Toolkit::default()
                .run_command("project.run-startup", &host.invocation(), None)
                .is_err()
        );
    }
}

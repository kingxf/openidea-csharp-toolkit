//! Adapter for named, workspace-local publish configurations and portable .pubxml files.
use crate::{
    choices, publish::Options, publish_profile as profile, publish_runner::Runner, solution,
};
use openidea_plugin::{
    Error, Event, FileDialog, FileFilter, Invocation, PickItem, Project, host,
    views::{Body, Button, Field, FieldValue, View, ViewEvent},
};
use std::collections::BTreeMap;

pub const VIEW: &str = "publish";
const STORAGE: &str = "publish-configurations";
type Profiles = BTreeMap<String, BTreeMap<String, Options>>;

fn load() -> Result<Profiles, Error> {
    match host::storage::get(STORAGE)? {
        Some(data) => serde_json::from_str(&data).map_err(|err| Error::Invalid(err.to_string())),
        None => Ok(BTreeMap::new()),
    }
}
fn save(profiles: &Profiles) -> Result<(), Error> {
    host::storage::set(
        STORAGE,
        &serde_json::to_string(profiles).map_err(|err| err.to_string())?,
    )
}
fn scope(root: &str, project: &str) -> String {
    format!("{root}\n{project}")
}
fn resolve_project(project: &Project, target: &str) -> Result<String, Error> {
    let path = solution::resolve(&project.root()?, target);
    if !solution::is_project(&path) {
        return Err("Choose an existing .NET project.".into());
    }
    project.read_file(&path)?;
    Ok(path)
}
fn text(key: &str, label: &str, value: &str) -> Field {
    Field::new(key, label, FieldValue::Text(value.into()))
}
fn check(key: &str, label: &str, value: bool) -> Field {
    Field::new(key, label, FieldValue::Checkbox(value))
}

#[derive(Default)]
pub struct Manager {
    root: String,
    project: String,
    name: String,
    options: Options,
    feedback: String,
    runner: Runner,
}
impl Manager {
    pub fn open(&mut self, root: &str, project: Option<&str>) {
        if self.root != root {
            self.root = root.into();
            self.project.clear();
            self.reset();
        }
        if let Some(project) = project {
            let project = solution::resolve(root, project);
            if self.project != project {
                self.project = project;
                self.reset();
            }
        }
    }
    fn reset(&mut self) {
        self.name.clear();
        self.options = Options::default();
        self.feedback.clear();
    }
    pub fn render(&mut self, ctx: &Invocation, preferred: Option<&str>) -> Result<View, Error> {
        let Some(project) = ctx.project() else {
            return Ok(View::message("Open a .NET project before publishing."));
        };
        let root = solution::resolve("", &project.root()?);
        self.open(&root, None);
        if self.runner.busy() {
            if !self.runner.belongs_to(&root) {
                return Ok(View::message("Publishing in another workspace."));
            }
            return Ok(View::new(Body::Form(vec![Field::new(
                "log",
                "Output",
                FieldValue::readonly_text(&self.runner.feedback, true),
            )]))
            .button(Button::new("cancel", "Cancel").icon("stop"))
            .status("Publishing…"));
        }
        if self.project.is_empty() {
            self.project = preferred
                .filter(|p| solution::is_project(p))
                .map(str::to_owned)
                .unwrap_or_default();
            if self.project.is_empty() {
                let mut candidates = Vec::new();
                for glob in ["**/*.csproj", "**/*.fsproj", "**/*.vbproj"] {
                    candidates.extend(project.find_files(glob, 1000)?);
                }
                candidates.sort();
                self.project = candidates.into_iter().next().unwrap_or_default();
            }
        }
        let mut frameworks = vec![String::new()];
        if let Ok(xml) = project.read_file(&self.project)
            && let Ok(details) = solution::project_details(&self.project, &xml)
        {
            frameworks.extend(details.frameworks);
        }
        if !frameworks.contains(&self.options.framework) {
            frameworks.push(self.options.framework.clone());
        }
        let profiles = load()?;
        let names = profiles
            .get(&scope(&root, &self.project))
            .map(|p| p.keys().cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        let o = &self.options;
        let mut fields = vec![
            text("project", "Project", &self.project),
            text("name", "Profile name", &self.name),
            Field::new(
                "saved",
                "Saved configurations",
                FieldValue::readonly_text(&names, false),
            ),
            text("configuration", "Configuration", &o.configuration),
            Field::new(
                "framework",
                "Target framework",
                FieldValue::Choice(frameworks, o.framework.clone()),
            ),
            text("runtime", "Runtime identifier (RID)", &o.runtime),
            text("runtimes", "Additional RIDs (comma-separated)", &o.runtimes),
            text(
                "output",
                "Output folder (relative to workspace; batch adds RID folders)",
                &o.output,
            ),
            check(
                "self-contained",
                "Self-contained deployment",
                o.self_contained,
            ),
            check("ready-to-run", "ReadyToRun", o.ready_to_run),
            check("single-file", "Single file", o.single_file),
            check("trim", "Trim unused assemblies", o.trim),
            choices(
                "trim-mode",
                "Trim mode",
                &["", "partial", "full"],
                &o.trim_mode,
            ),
            check("aot", "Native AOT", o.aot),
            choices(
                "debug-type",
                "Debug symbols",
                &["", "none", "portable", "embedded", "full", "pdbonly"],
                &o.debug_type,
            ),
            check(
                "clean",
                "Run dotnet clean before publishing (not recursive deletion)",
                o.clean_output,
            ),
            choices(
                "before",
                "Before publish",
                &["", "restore", "build", "test"],
                &o.before_publish,
            ),
            choices(
                "after",
                "After successful publish",
                &["", "restore", "build", "test"],
                &o.after_publish,
            ),
            Field::new(
                "environment",
                "Environment (NAME=VALUE per line, not saved; no secrets)",
                FieldValue::Multiline(o.environment.clone()),
            ),
        ];
        if !self.feedback.is_empty() {
            fields.push(Field::new(
                "feedback",
                "Preview / status",
                FieldValue::readonly_text(&self.feedback, true),
            ));
        }
        Ok(View::new(Body::Form(fields))
            .button(Button::new("browse", "Choose project").icon("folder"))
            .button(Button::new("new", "New configuration"))
            .button(Button::new("load", "Load configuration"))
            .button(Button::new("save", "Save configuration"))
            .button(Button::new("delete", "Delete saved configuration"))
            .button(Button::new("import", "Import .pubxml"))
            .button(Button::new("export", "Export .pubxml"))
            .button(Button::new("preview", "Preview commands"))
            .button(Button::new("run", "Publish").icon("run"))
            .status(".NET Publish"))
    }
    pub fn handle_event(&mut self, event: &Event, ctx: &Invocation) {
        let was_owned = self.runner.belongs_to(&self.root);
        if self.runner.event(event, ctx) {
            if was_owned
                && !self.runner.busy()
                && ctx
                    .project()
                    .and_then(|p| p.root().ok())
                    .map(|r| solution::resolve("", &r))
                    .as_deref()
                    == Some(&self.root)
            {
                self.feedback = std::mem::take(&mut self.runner.feedback);
            }
            host::refresh_view(VIEW);
        }
    }
    pub fn handle(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        let project = ctx
            .project()
            .ok_or("Open a .NET workspace before publishing.")?;
        let root = solution::resolve("", &project.root()?);
        if self.runner.busy() {
            if event == ViewEvent::Button("cancel".into()) {
                if !self.runner.belongs_to(&root) {
                    return Err("No publish operation in this workspace.".into());
                }
                let result = self.runner.cancel(&root);
                self.feedback = std::mem::take(&mut self.runner.feedback);
                host::refresh_view(VIEW);
                return result;
            }
            return Ok(());
        }
        if self.root != root {
            self.open(&root, None);
            host::refresh_view(VIEW);
            return Err("Workspace changed; review the configuration again.".into());
        }
        match event {
            ViewEvent::Field(key, value) => {
                self.feedback.clear();
                match key.as_str() {
                    "project" => {
                        if self.project != value {
                            self.project = solution::resolve(&root, &value);
                            self.reset();
                        }
                    }
                    "name" => self.name = value,
                    "configuration" => self.options.configuration = value,
                    "framework" => self.options.framework = value,
                    "runtime" => self.options.runtime = value,
                    "runtimes" => self.options.runtimes = value,
                    "output" => self.options.output = value,
                    "self-contained" => self.options.self_contained = value == "true",
                    "ready-to-run" => self.options.ready_to_run = value == "true",
                    "single-file" => self.options.single_file = value == "true",
                    "trim" => self.options.trim = value == "true",
                    "trim-mode" => self.options.trim_mode = value,
                    "aot" => self.options.aot = value == "true",
                    "debug-type" => self.options.debug_type = value,
                    "clean" => self.options.clean_output = value == "true",
                    "before" => self.options.before_publish = value,
                    "after" => self.options.after_publish = value,
                    "environment" => self.options.environment = value,
                    _ => (),
                }
            }
            ViewEvent::Button(id) if id == "new" => self.reset(),
            ViewEvent::Button(id) if id == "browse" => {
                let dialog = FileDialog {
                    filters: vec![FileFilter {
                        name: ".NET project".into(),
                        extensions: vec!["csproj".into(), "fsproj".into(), "vbproj".into()],
                    }],
                    ..Default::default()
                };
                if let Some(path) = host::pick_file("Choose project to publish", &dialog)? {
                    self.project = resolve_project(&project, &path)?;
                    self.reset();
                }
            }
            ViewEvent::Button(id) => {
                self.project = resolve_project(&project, &self.project)?;
                let scope = scope(&root, &self.project);
                match id.as_str() {
                    "save" => {
                        profile::validate_name(&self.name)?;
                        self.options.execution_plan(&self.project)?;
                        let mut profiles = load()?;
                        let entries = profiles.entry(scope).or_default();
                        if entries.contains_key(&self.name)
                            && !host::confirm(
                                "Update configuration?",
                                &format!("Replace saved configuration {}?", self.name),
                            )?
                        {
                            return Ok(());
                        }
                        let mut options = self.options.clone();
                        options.environment.clear();
                        entries.insert(self.name.clone(), options);
                        save(&profiles)?;
                        self.feedback = format!(
                            "Saved {} (environment variables are not persisted).",
                            self.name
                        );
                    }
                    "load" => {
                        let profiles = load()?;
                        let Some(entries) = profiles.get(&scope) else {
                            self.feedback = "No saved configurations for this project.".into();
                            host::refresh_view(VIEW);
                            return Ok(());
                        };
                        let items = entries
                            .keys()
                            .map(|n| PickItem::new(n, n))
                            .collect::<Vec<_>>();
                        if let Some(name) = host::pick("Load publish configuration", &items)? {
                            self.options =
                                entries.get(&name).ok_or("Unknown configuration.")?.clone();
                            self.name = name;
                            self.feedback =
                                "Configuration loaded; review before publishing.".into();
                        }
                    }
                    "delete" => {
                        let mut profiles = load()?;
                        if let Some(entries) = profiles.get_mut(&scope)
                            && entries.contains_key(&self.name)
                            && host::confirm(
                                "Delete saved configuration?",
                                &format!(
                                    "Delete {} from toolkit storage? Project files will not be removed.",
                                    self.name
                                ),
                            )?
                        {
                            entries.remove(&self.name);
                            save(&profiles)?;
                            self.reset();
                            self.feedback = "Saved configuration deleted.".into();
                        }
                    }
                    "import" => {
                        let dialog = FileDialog {
                            filters: vec![FileFilter {
                                name: "Publish profiles".into(),
                                extensions: vec!["pubxml".into()],
                            }],
                            ..Default::default()
                        };
                        if let Some(path) =
                            host::pick_file("Import a folder .pubxml from this workspace", &dialog)?
                        {
                            let path = solution::resolve(&root, &path);
                            if solution::extension(&path) != "pubxml" {
                                return Err("Choose a .pubxml file.".into());
                            }
                            let xml = project.read_file(&path)?;
                            let mut options = profile::from_xml(&xml, &self.project)?;
                            if !options.output.is_empty() {
                                options.output = solution::resolve(
                                    solution::parent(&self.project),
                                    &options.output,
                                );
                            }
                            let name = solution::name(&path).rsplit_once('.').unwrap().0;
                            profile::validate_name(name)?;
                            self.name = name.into();
                            self.options = options;
                            self.feedback = "Imported static folder profile. Review and Save to keep it in toolkit storage.".into();
                        }
                    }
                    "export" => {
                        let path = profile::path(&self.project, &self.name)?;
                        let mut options = self.options.clone();
                        if !options.output.trim().is_empty() {
                            options.output = solution::resolve(&root, options.output.trim());
                        }
                        let xml = profile::to_xml(&options, &self.project)?;
                        if project.exists(&path)? {
                            self.feedback = format!(
                                "Export did not overwrite existing profile: {path}. Choose another name, or edit the file in the IDE.\n{xml}"
                            );
                        } else if host::confirm(
                            "Export publish profile?",
                            &format!("Create {path}\n\n{xml}"),
                        )? {
                            if project.exists(&path)? {
                                return Err(
                                    "Profile appeared after preview; export stopped.".into()
                                );
                            }
                            project.write_file(&path, &xml)?;
                            if project.read_file(&path)? != xml {
                                return Err(
                                    "Profile was written but verification did not match.".into()
                                );
                            }
                            self.feedback = format!("Exported {path}");
                        }
                    }
                    "preview" | "run" => {
                        let commands = self.options.execution_plan(&self.project)?;
                        let environment = self.options.environment_pairs()?;
                        self.feedback = commands
                            .iter()
                            .map(|args| format!("dotnet {args:?}"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        if !environment.is_empty() {
                            self.feedback.push_str("\nEnvironment names: ");
                            self.feedback.push_str(
                                &environment
                                    .iter()
                                    .map(|(n, _)| n.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            );
                        }
                        if id == "run"
                            && host::confirm("Run publish configuration?", &self.feedback)?
                        {
                            self.runner.start(&project, commands, environment)?;
                        }
                    }
                    _ => (),
                }
            }
            _ => (),
        }
        host::refresh_view(VIEW);
        Ok(())
    }
}

use serde::{Deserialize, Serialize};

use crate::solution;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub configuration: String,
    pub framework: String,
    /// A single RID used by the command form. `runtimes` is used for batch preview.
    pub runtime: String,
    pub runtimes: String,
    pub output: String,
    pub self_contained: bool,
    pub ready_to_run: bool,
    pub single_file: bool,
    pub trim: bool,
    pub trim_mode: String,
    pub aot: bool,
    pub debug_type: String,
    /// Requests a `dotnet clean` preflight; custom output folders cannot be deleted safely by the current host API.
    pub clean_output: bool,
    /// Newline-separated `NAME=VALUE` entries. Values are never put in the command line.
    pub environment: String,
    /// Optional, explicit dotnet task verbs (restore/build/test).
    pub before_publish: String,
    pub after_publish: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            configuration: "Release".into(),
            framework: String::new(),
            runtime: String::new(),
            runtimes: String::new(),
            output: String::new(),
            self_contained: false,
            ready_to_run: false,
            single_file: false,
            trim: false,
            trim_mode: String::new(),
            aot: false,
            debug_type: String::new(),
            clean_output: false,
            environment: String::new(),
            before_publish: String::new(),
            after_publish: String::new(),
        }
    }
}

fn valid_atom(label: &str, value: &str) -> Result<(), String> {
    if !value.is_empty()
        && (!value.as_bytes()[0].is_ascii_alphanumeric()
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_ ".contains(&b)))
    {
        return Err(format!("Invalid {label}: {value}"));
    }
    Ok(())
}

fn validate_environment(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut result = Vec::<(String, String)>::new();
    for (line_no, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            return Err(format!(
                "Environment variable line {} must use NAME=VALUE.",
                line_no + 1
            ));
        };
        if name.is_empty()
            || name.len() > 256
            || name.contains(['=', '\0'])
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || value.contains('\0')
            || value.len() > 4096
        {
            return Err(format!(
                "Invalid environment variable on line {}.",
                line_no + 1
            ));
        }
        if result
            .iter()
            .any(|(current, _)| current.eq_ignore_ascii_case(name))
        {
            return Err(format!("Environment variable is duplicated: {name}"));
        }
        result.push((name.to_owned(), value.to_owned()));
    }
    if result.len() > 64 {
        return Err("At most 64 environment variables are supported.".into());
    }
    Ok(result)
}

impl Options {
    pub fn runtime_list(&self) -> Result<Vec<String>, String> {
        let mut result = Vec::<String>::new();
        for raw in self
            .runtimes
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .chain(std::iter::once(self.runtime.trim()))
        {
            let rid = raw.trim();
            if rid.is_empty() || result.iter().any(|current| current == rid) {
                continue;
            }
            valid_atom("Runtime identifier (RID)", rid)?;
            result.push(rid.to_owned());
        }
        if result.len() > 16 {
            return Err("A batch may contain at most 16 runtimes.".into());
        }
        Ok(result)
    }

    pub fn arguments(&self, project: &str) -> Result<Vec<String>, String> {
        if project.starts_with('-') || !solution::is_project(project) {
            return Err("Choose a .NET project file to publish.".into());
        }
        let configuration = self.configuration.trim();
        let runtime = self.runtime.trim();
        let framework = self.framework.trim();
        if configuration.is_empty() {
            return Err("Configuration is required.".into());
        }
        for (label, value) in [
            ("Configuration", configuration),
            ("Target framework", framework),
            ("Runtime", runtime),
        ] {
            valid_atom(label, value)?;
        }
        let runtimes = self.runtime_list()?;
        validate_environment(&self.environment)?;
        for task in [&self.before_publish, &self.after_publish] {
            if !matches!(task.as_str(), "" | "restore" | "build" | "test") {
                return Err("Choose restore, build, test or no task.".into());
            }
        }
        if (self.self_contained || self.ready_to_run || self.single_file || self.aot)
            && runtimes.is_empty()
        {
            return Err("Choose a target runtime (RID) for these options.".into());
        }
        if (self.trim || self.aot) && !self.self_contained {
            return Err("Trimming and Native AOT require self-contained deployment.".into());
        }
        if self.aot && (self.ready_to_run || self.single_file || !self.trim_mode.is_empty()) {
            return Err(
                "Use Native AOT without ReadyToRun, single-file bundling, or a custom trim mode."
                    .into(),
            );
        }
        if !matches!(self.trim_mode.as_str(), "" | "partial" | "full")
            || (!self.trim && !self.trim_mode.is_empty())
        {
            return Err("Enable trimming before selecting a trim mode.".into());
        }
        if !matches!(
            self.debug_type.as_str(),
            "" | "none" | "portable" | "embedded" | "full" | "pdbonly"
        ) {
            return Err("Invalid debug information format.".into());
        }
        let output = self.output.trim();
        if output.starts_with('-') || output.chars().any(char::is_control) {
            return Err("Invalid publish output path.".into());
        }
        self.arguments_for_runtime(
            project,
            runtimes.first().map(String::as_str).unwrap_or(runtime),
        )
    }

    fn arguments_for_runtime(&self, project: &str, runtime: &str) -> Result<Vec<String>, String> {
        if project.starts_with('-') || !solution::is_project(project) {
            return Err("Choose a .NET project file to publish.".into());
        }
        let configuration = self.configuration.trim();
        let framework = self.framework.trim();
        if configuration.is_empty() {
            return Err("Configuration is required.".into());
        }
        valid_atom("Configuration", configuration)?;
        valid_atom("Target framework", framework)?;
        valid_atom("Runtime", runtime)?;
        let output = self.output.trim();
        if output.starts_with('-') || output.chars().any(char::is_control) {
            return Err("Invalid publish output path.".into());
        }
        let mut args = vec![
            "publish".into(),
            project.into(),
            "--configuration".into(),
            configuration.into(),
        ];
        args.push(
            if self.self_contained {
                "--self-contained"
            } else {
                "--no-self-contained"
            }
            .into(),
        );
        for (key, value) in [
            ("--framework", framework),
            ("--runtime", runtime),
            ("--output", output),
        ] {
            if !value.is_empty() {
                args.extend([key.into(), value.into()]);
            }
        }
        for (key, enabled) in [
            ("PublishReadyToRun", self.ready_to_run),
            ("PublishSingleFile", self.single_file),
            ("PublishTrimmed", self.trim),
            ("PublishAot", self.aot),
        ] {
            args.push(format!("-p:{key}={enabled}"));
        }
        for (key, value) in [
            ("TrimMode", &self.trim_mode),
            ("DebugType", &self.debug_type),
        ] {
            if !value.is_empty() {
                args.push(format!("-p:{key}={value}"));
            }
        }
        Ok(args)
    }

    pub fn batch_arguments(&self, project: &str) -> Result<Vec<Vec<String>>, String> {
        self.arguments(project)?;
        let runtimes = self.runtime_list()?;
        if runtimes.is_empty() {
            return Ok(vec![self.arguments_for_runtime(project, "")?]);
        }
        let mut commands = Vec::new();
        for runtime in &runtimes {
            let mut options = self.clone();
            if runtimes.len() > 1 && options.output.trim().is_empty() {
                return Err("Set an explicit output folder for multi-RID publishing; the toolkit creates one subfolder per RID.".into());
            }
            if runtimes.len() > 1 {
                options.output = solution::resolve(options.output.trim(), runtime);
            }
            commands.push(options.arguments_for_runtime(project, runtime)?);
        }
        Ok(commands)
    }

    pub fn execution_plan(&self, project: &str) -> Result<Vec<Vec<String>>, String> {
        let mut commands = self.batch_arguments(project)?;
        if self.clean_output {
            commands.insert(
                0,
                vec![
                    "clean".into(),
                    project.into(),
                    "--configuration".into(),
                    self.configuration.clone(),
                ],
            );
        }
        if !self.before_publish.is_empty() {
            commands.insert(0, vec![self.before_publish.clone(), project.into()]);
        }
        if !self.after_publish.is_empty() {
            commands.push(vec![self.after_publish.clone(), project.into()]);
        }
        Ok(commands)
    }

    pub fn environment_pairs(&self) -> Result<Vec<(String, String)>, String> {
        validate_environment(&self.environment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framework_dependent_single_file_keeps_paths_as_arguments() {
        let args = Options {
            runtime: "win-arm64".into(),
            framework: "net10.0".into(),
            single_file: true,
            output: "C:/my project/publish".into(),
            ..Default::default()
        }
        .arguments("C:/my project/App.csproj")
        .unwrap();
        assert_eq!(args[1], "C:/my project/App.csproj");
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--output", "C:/my project/publish"])
        );
        assert!(args.contains(&"--no-self-contained".into()));
        assert!(args.contains(&"-p:PublishSingleFile=true".into()));
    }

    #[test]
    fn rejects_incompatible_options_before_launch() {
        let mut options = Options {
            trim: true,
            runtime: "win-x64".into(),
            ..Default::default()
        };
        assert!(options.arguments("App.csproj").is_err());
        options.self_contained = true;
        assert!(options.arguments("App.csproj").is_ok());
        options.runtime.clear();
        assert!(options.arguments("App.csproj").is_err());
    }

    #[test]
    fn expands_multiple_rids_without_shell_quoting() {
        let options = Options {
            runtimes: "win-x64, linux-arm64;win-x64".into(),
            output: "artifacts".into(),
            ..Default::default()
        };
        let commands = options.batch_arguments("App.csproj").unwrap();
        assert_eq!(commands.len(), 2);
        assert!(
            commands[0]
                .windows(2)
                .any(|pair| pair == ["--runtime", "win-x64"])
        );
        assert!(
            commands[1]
                .windows(2)
                .any(|pair| pair == ["--runtime", "linux-arm64"])
        );
    }

    #[test]
    fn validates_environment_as_structured_data() {
        let options = Options {
            environment: "ASPNETCORE_ENVIRONMENT=Development\nPORT=8080".into(),
            ..Default::default()
        };
        assert_eq!(options.environment_pairs().unwrap().len(), 2);
        assert!(
            Options {
                environment: "PORT".into(),
                ..Default::default()
            }
            .environment_pairs()
            .is_err()
        );
    }
}

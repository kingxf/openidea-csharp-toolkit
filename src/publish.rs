use serde::{Deserialize, Serialize};

use crate::solution;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub configuration: String,
    pub framework: String,
    pub runtime: String,
    pub output: String,
    pub self_contained: bool,
    pub ready_to_run: bool,
    pub single_file: bool,
    pub trim: bool,
    pub trim_mode: String,
    pub aot: bool,
    pub debug_type: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            configuration: "Release".into(),
            framework: String::new(),
            runtime: String::new(),
            output: String::new(),
            self_contained: false,
            ready_to_run: false,
            single_file: false,
            trim: false,
            trim_mode: String::new(),
            aot: false,
            debug_type: String::new(),
        }
    }
}

impl Options {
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
            if !value.is_empty()
                && (!value.as_bytes()[0].is_ascii_alphanumeric()
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-_ ".contains(&b)))
            {
                return Err(format!("Invalid {label}: {value}"));
            }
        }
        if (self.self_contained || self.ready_to_run || self.single_file || self.aot)
            && runtime.is_empty()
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
}

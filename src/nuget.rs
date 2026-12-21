use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Installed,
    Outdated,
    Vulnerable,
    Deprecated,
    Search,
}
impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Installed => "Installed",
            Self::Outdated => "Outdated",
            Self::Vulnerable => "Vulnerable",
            Self::Deprecated => "Deprecated",
            Self::Search => "Search results",
        }
    }
    pub fn flag(self) -> Option<&'static str> {
        match self {
            Self::Outdated => Some("--outdated"),
            Self::Vulnerable => Some("--vulnerable"),
            Self::Deprecated => Some("--deprecated"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Package {
    pub id: String,
    pub project: String,
    pub framework: String,
    pub requested: String,
    pub resolved: String,
    pub latest: String,
    pub transitive: bool,
    pub warnings: Vec<String>,
    pub alternative: String,
    pub source: String,
    pub downloads: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub project: String,
    pub id: String,
    pub before: String,
    pub after: String,
}

pub fn list_arguments(project: &str, major: u32, mode: Mode) -> Vec<String> {
    let mut args = if major >= 10 {
        vec![
            "package".into(),
            "list".into(),
            "--project".into(),
            project.into(),
        ]
    } else {
        vec!["list".into(), project.into(), "package".into()]
    };
    if major >= 10 {
        args.push("--no-restore".into());
    }
    if let Some(flag) = mode.flag() {
        args.push(flag.into());
    }
    args.extend([
        "--include-transitive".into(),
        "--format".into(),
        "json".into(),
        "--output-version".into(),
        "1".into(),
    ]);
    args
}

pub fn search_arguments(
    query: &str,
    source: Option<&str>,
    prerelease: bool,
) -> Result<Vec<String>, String> {
    let query = query.trim();
    if query.is_empty()
        || query.starts_with('-')
        || query.len() > 256
        || query.chars().any(char::is_control)
    {
        return Err("Enter a package search term (1–256 characters).".into());
    }
    let mut args = vec![
        "package".into(),
        "search".into(),
        query.into(),
        "--format".into(),
        "json".into(),
        "--take".into(),
        "50".into(),
    ];
    if let Some(source) = source.filter(|s| !s.trim().is_empty()) {
        if source.chars().any(char::is_control) {
            return Err("Invalid NuGet source.".into());
        }
        args.extend(["--source".into(), source.into()]);
    }
    if prerelease {
        args.push("--prerelease".into());
    }
    Ok(args)
}

pub fn parse_list(text: &str, mode: Mode) -> Result<Vec<Package>, String> {
    let json: Value =
        serde_json::from_str(text).map_err(|e| format!("NuGet returned invalid JSON: {e}"))?;
    let version = json
        .get("version")
        .and_then(Value::as_u64)
        .ok_or("NuGet output is missing schema version")?;
    if version != 1 {
        return Err(format!("Unsupported NuGet JSON output version: {version}"));
    }
    let errors = array(&json, "problems")
        .iter()
        .filter(|p| {
            p.get("level")
                .and_then(Value::as_str)
                .is_some_and(|v| v.eq_ignore_ascii_case("error"))
        })
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>();
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let mut output = Vec::new();
    let mut seen = BTreeSet::new();
    for project in array(&json, "projects") {
        let project_path = string(project, "path");
        for framework in array(project, "frameworks") {
            let framework_name = string(framework, "framework");
            for (key, transitive) in [("topLevelPackages", false), ("transitivePackages", true)] {
                for value in array(framework, key) {
                    let id = string(value, "id");
                    if id.is_empty() {
                        continue;
                    }
                    let identity = format!(
                        "{}\0{}\0{}\0{transitive}",
                        project_path.to_ascii_lowercase(),
                        framework_name.to_ascii_lowercase(),
                        id.to_ascii_lowercase()
                    );
                    if !seen.insert(identity) {
                        continue;
                    }
                    let mut warnings = array(value, "vulnerabilities")
                        .iter()
                        .map(|issue| {
                            let severity = string(issue, "severity");
                            let advisory = string(issue, "advisoryurl");
                            if advisory.is_empty() {
                                severity
                            } else {
                                format!("{severity}: {advisory}")
                            }
                        })
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>();
                    let reasons = array(value, "deprecationReasons")
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ");
                    let vulnerable = !warnings.is_empty();
                    if !reasons.is_empty() {
                        warnings.push(format!("Deprecated: {reasons}"));
                    }
                    let alternative = value
                        .get("alternativePackage")
                        .map(|a| {
                            let id = string(a, "id");
                            let range = string(a, "versionRange");
                            if range.is_empty() {
                                id
                            } else {
                                format!("{id} {range}")
                            }
                        })
                        .unwrap_or_default();
                    let package = Package {
                        id,
                        project: project_path.clone(),
                        framework: framework_name.clone(),
                        requested: string(value, "requestedVersion"),
                        resolved: string(value, "resolvedVersion"),
                        latest: string(value, "latestVersion"),
                        transitive,
                        warnings,
                        alternative,
                        ..Default::default()
                    };
                    if mode == Mode::Outdated
                        && (package.latest.is_empty() || package.latest == package.resolved)
                    {
                        continue;
                    }
                    if mode == Mode::Vulnerable && !vulnerable {
                        continue;
                    }
                    if mode == Mode::Deprecated
                        && reasons.is_empty()
                        && package.alternative.is_empty()
                    {
                        continue;
                    }
                    output.push(package);
                }
            }
        }
    }
    output.sort_by(|a, b| {
        a.project
            .cmp(&b.project)
            .then(a.id.to_ascii_lowercase().cmp(&b.id.to_ascii_lowercase()))
            .then(a.framework.cmp(&b.framework))
    });
    Ok(output)
}

pub fn parse_search(text: &str) -> Result<Vec<Package>, String> {
    let json: Value =
        serde_json::from_str(text).map_err(|e| format!("NuGet returned invalid JSON: {e}"))?;
    let mut output = Vec::new();
    for source in array(&json, "searchResult") {
        let source_name = string(source, "sourceName");
        for value in array(source, "packages") {
            let id = string(value, "id");
            if id.is_empty() {
                continue;
            }
            output.push(Package {
                id,
                latest: string(value, "latestVersion"),
                source: source_name.clone(),
                downloads: value
                    .get("totalDownloads")
                    .and_then(Value::as_u64)
                    .unwrap_or_default(),
                ..Default::default()
            });
        }
    }
    Ok(output)
}

fn array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}
fn string(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

pub fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = r#"{"version":1,"problems":[],"projects":[{"path":"src/App.csproj","frameworks":[{"framework":"net10.0","topLevelPackages":[{"id":"Serilog","requestedVersion":"4.0.0","resolvedVersion":"4.0.0","latestVersion":"4.1.0","vulnerabilities":[{"severity":"High","advisoryurl":"https://example.test/advisory"}]},{"id":"Old.Package","resolvedVersion":"1.0.0","deprecationReasons":["Legacy"],"alternativePackage":{"id":"New.Package","versionRange":"[2.0.0,)"}}],"transitivePackages":[{"id":"Microsoft.Extensions.Logging","resolvedVersion":"9.0.0"}]}]}]}"#;

    #[test]
    fn parses_direct_transitive_outdated_vulnerable_and_deprecated_packages() {
        let all = parse_list(REPORT, Mode::Installed).unwrap();
        assert_eq!(all.len(), 3);
        assert!(
            all.iter()
                .any(|p| p.id == "Microsoft.Extensions.Logging" && p.transitive)
        );
        assert_eq!(parse_list(REPORT, Mode::Outdated).unwrap().len(), 1);
        assert_eq!(
            parse_list(REPORT, Mode::Vulnerable).unwrap()[0].warnings,
            ["High: https://example.test/advisory"]
        );
        assert_eq!(
            parse_list(REPORT, Mode::Deprecated).unwrap()[0].alternative,
            "New.Package [2.0.0,)"
        );
    }

    #[test]
    fn rejects_cli_errors_and_unsafe_package_identifiers() {
        let error =
            r#"{"version":1,"problems":[{"level":"error","text":"restore failed"}],"projects":[]}"#;
        assert!(
            parse_list(error, Mode::Installed)
                .unwrap_err()
                .contains("restore failed")
        );
        assert!(!valid_id("Bad;id"));
        assert!(search_arguments("\n", None, false).is_err());
    }

    #[test]
    fn builds_modern_and_legacy_cli_arguments() {
        assert_eq!(
            list_arguments("App.csproj", 9, Mode::Installed)[..3],
            ["list", "App.csproj", "package"]
        );
        assert_eq!(
            list_arguments("App.csproj", 11, Mode::Outdated),
            [
                "package",
                "list",
                "--project",
                "App.csproj",
                "--no-restore",
                "--outdated",
                "--include-transitive",
                "--format",
                "json",
                "--output-version",
                "1"
            ]
        );
    }

    #[test]
    fn parses_package_search_source_and_downloads() {
        let json = r#"{"version":2,"problems":[],"searchResult":[{"sourceName":"https://api.nuget.org/v3/index.json","packages":[{"id":"Serilog","latestVersion":"4.1.0","totalDownloads":1234}]}]}"#;
        let package = &parse_search(json).unwrap()[0];
        assert_eq!(package.source, "https://api.nuget.org/v3/index.json");
        assert_eq!(package.downloads, 1234);
    }
}

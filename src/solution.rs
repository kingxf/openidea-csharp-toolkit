use std::collections::{BTreeMap, BTreeSet};

pub const EXTENSIONS: [&str; 5] = ["sln", "slnx", "csproj", "fsproj", "vbproj"];

#[derive(Debug, Default)]
pub struct Solution {
    pub projects: Vec<Project>,
    pub configurations: BTreeSet<(String, String)>,
}

#[derive(Debug, Default)]
pub struct Project {
    pub path: String,
    pub label: String,
    pub folders: Vec<String>,
    pub dependencies: BTreeSet<String>,
}

pub fn name(path: &str) -> &str {
    path.rsplit(['/', char::from(92)]).next().unwrap_or(path)
}
pub fn parent(path: &str) -> &str {
    path.rfind(['/', char::from(92)]).map_or("", |i| {
        &path[..if i == 0 || i == 2 && path.as_bytes()[1] == b':' {
            i + 1
        } else {
            i
        }]
    })
}
pub fn extension(path: &str) -> String {
    name(path)
        .rsplit_once('.')
        .map_or("", |(_, ext)| ext)
        .to_ascii_lowercase()
}
pub fn is_project(path: &str) -> bool {
    EXTENSIONS[2..].contains(&extension(path).as_str())
}
pub fn is_solution(path: &str) -> bool {
    EXTENSIONS[..2].contains(&extension(path).as_str())
}

// WASI paths use Unix syntax even when the IDE runs on Windows.
pub fn resolve(base: &str, path: &str) -> String {
    let path = path.replace(char::from(92), "/");
    let full = if path.starts_with('/') || path.as_bytes().get(1) == Some(&b':') || base.is_empty()
    {
        path
    } else {
        format!(
            "{}/{}",
            base.replace(char::from(92), "/").trim_end_matches('/'),
            path
        )
    };
    let prefix = if full.starts_with("//") {
        "//"
    } else if full.starts_with('/') {
        "/"
    } else {
        ""
    };
    let protected = if prefix == "//" {
        2
    } else if full.as_bytes().get(1) == Some(&b':') {
        1
    } else {
        0
    };
    let mut parts = Vec::new();
    for part in full.split('/') {
        match part {
            "" | "." => (),
            ".." if parts.len() > protected && parts.last() != Some(&"..") => {
                parts.pop();
            }
            ".." if !prefix.is_empty() || protected > 0 => (),
            _ => parts.push(part),
        }
    }
    let suffix = if protected == 1 && parts.len() == 1 && full.as_bytes().get(2) == Some(&b'/') {
        "/"
    } else {
        ""
    };
    format!("{prefix}{}{suffix}", parts.join("/"))
}

pub fn load(path: &str, text: &str) -> Result<Solution, String> {
    match extension(path).as_str() {
        "sln" => legacy(parent(path), text),
        "slnx" => xml(parent(path), text),
        _ if is_project(path) => {
            project_details(path, text)?;
            Ok(Solution {
                projects: vec![entry(path.into(), None)],
                ..Default::default()
            })
        }
        _ => Err(format!("Unsupported solution or project: {path}")),
    }
}

fn entry(path: String, label: Option<&str>) -> Project {
    let label = label
        .unwrap_or_else(|| {
            name(&path)
                .rsplit_once('.')
                .map_or(name(&path), |(stem, _)| stem)
        })
        .to_owned();
    Project {
        label,
        path,
        ..Default::default()
    }
}

fn xml(base: &str, text: &str) -> Result<Solution, String> {
    let document = roxmltree::Document::parse(text).map_err(|error| error.to_string())?;
    let root = document.root_element();
    if !root.has_tag_name("Solution") {
        return Err("Expected a Solution root element".into());
    }
    let mut solution = Solution::default();
    let configs = root.children().find(|n| n.has_tag_name("Configurations"));
    let options = |tag, defaults: &[&str]| {
        let values = configs
            .into_iter()
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name(tag))
            .filter_map(|n| n.attribute("Name"))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if values.is_empty() {
            defaults.iter().map(|v| (*v).into()).collect()
        } else {
            values
        }
    };
    for config in options("BuildType", &["Debug", "Release"]) {
        for platform in options("Platform", &["Any CPU"]) {
            solution.configurations.insert((config.clone(), platform));
        }
    }
    for node in root.descendants().filter(|n| n.has_tag_name("Project")) {
        let path = node
            .attribute("Path")
            .ok_or("SLNX Project is missing Path")?;
        if !is_project(path) {
            continue;
        }
        let mut project = entry(resolve(base, path), node.attribute("DisplayName"));
        project.folders = node
            .ancestors()
            .filter(|n| n.has_tag_name("Folder"))
            .filter_map(|n| n.attribute("Name"))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .flat_map(|f| f.split('/'))
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        project.dependencies = node
            .children()
            .filter(|n| n.has_tag_name("BuildDependency"))
            .filter_map(|n| n.attribute("Project"))
            .map(|p| resolve(base, p))
            .collect();
        solution.projects.push(project);
    }
    Ok(solution)
}

fn legacy(base: &str, text: &str) -> Result<Solution, String> {
    if !text
        .trim_start_matches(char::from_u32(0xfeff).unwrap())
        .trim_start()
        .starts_with("Microsoft Visual Studio Solution File")
    {
        return Err("Expected a Visual Studio solution header".into());
    }
    let mut solution = Solution::default();
    let mut projects = Vec::new();
    let mut folders = BTreeMap::new();
    let mut parents = BTreeMap::new();
    let mut deps = BTreeMap::<String, Vec<String>>::new();
    let mut current = String::new();
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if line.starts_with("Project(") {
            let fields = line
                .split(char::from(34))
                .skip(1)
                .step_by(2)
                .collect::<Vec<_>>();
            let [kind, label, path, guid] = fields.as_slice() else {
                return Err(format!("Invalid project entry: {line}"));
            };
            current = guid.to_ascii_uppercase();
            if [
                "{2150E333-8FDC-42A3-9474-1A3956D46DE8}",
                "{66A26720-8FB5-11D2-AA7E-00C04F688DDE}",
            ]
            .contains(&kind.to_ascii_uppercase().as_str())
            {
                folders.insert(current.clone(), *label);
            } else if is_project(path) {
                projects.push((current.clone(), entry(resolve(base, path), Some(label))));
            }
        } else if let Some(rest) = line
            .strip_prefix("GlobalSection(")
            .or_else(|| line.strip_prefix("ProjectSection("))
        {
            section = rest.split(')').next().unwrap_or_default();
        } else if line.starts_with("End") {
            section = "";
        } else if let Some((key, value)) = line.split_once('=') {
            match section {
                "NestedProjects" => {
                    parents.insert(
                        key.trim().to_ascii_uppercase(),
                        value.trim().to_ascii_uppercase(),
                    );
                }
                "ProjectDependencies" => deps
                    .entry(current.clone())
                    .or_default()
                    .push(key.trim().to_ascii_uppercase()),
                "SolutionConfigurationPlatforms" => {
                    if let Some((config, platform)) = key.trim().split_once('|') {
                        solution
                            .configurations
                            .insert((config.trim().into(), platform.trim().into()));
                    }
                }
                _ => (),
            }
        }
    }
    let paths: BTreeMap<_, _> = projects
        .iter()
        .map(|(id, p)| (id.clone(), p.path.clone()))
        .collect();
    for (id, mut project) in projects {
        let mut seen = BTreeSet::new();
        let mut next = parents.get(&id);
        while let Some(folder) = next.filter(|f| seen.insert(*f)) {
            if let Some(label) = folders.get(folder) {
                project.folders.push((*label).into());
            }
            next = parents.get(folder);
        }
        project.folders.reverse();
        project.dependencies = deps
            .remove(&id)
            .into_iter()
            .flatten()
            .filter_map(|d| paths.get(&d).cloned())
            .collect();
        solution.projects.push(project);
    }
    Ok(solution)
}

#[derive(Debug, Default)]
pub struct ProjectDetails {
    pub frameworks: BTreeSet<String>,
    pub references: BTreeSet<String>,
}

pub fn project_details(path: &str, text: &str) -> Result<ProjectDetails, String> {
    let document = roxmltree::Document::parse(text).map_err(|error| error.to_string())?;
    let root = document.root_element();
    if root.tag_name().name() != "Project" {
        return Err("Expected an MSBuild Project root element".into());
    }
    let mut result = ProjectDetails::default();
    for group in root.children().filter(|n| n.is_element()) {
        for node in group.children().filter(|n| n.is_element()) {
            match (group.tag_name().name(), node.tag_name().name()) {
                (
                    "PropertyGroup",
                    "TargetFramework" | "TargetFrameworks" | "TargetFrameworkVersion",
                ) => {
                    result.frameworks.extend(
                        node.text()
                            .unwrap_or_default()
                            .split(';')
                            .map(str::trim)
                            .filter(|v| !v.is_empty())
                            .map(str::to_owned),
                    );
                }
                ("ItemGroup", "ProjectReference") => {
                    if let Some(value) = node.attribute("Include") {
                        result.references.insert(resolve(parent(path), value));
                    }
                }
                _ => (),
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slnx_reads_projects_folders_and_build_dependencies() {
        let model = load("C:/work/App.slnx", r#"<Solution>
            <Configurations><BuildType Name="QA"/><Platform Name="x64"/></Configurations>
            <Folder Name="/Services/Core/"><Project Path="src/A.csproj"><BuildDependency Project="lib/B.fsproj"/></Project></Folder>
            <Project Path="lib/B.fsproj"/>
        </Solution>"#).unwrap();
        assert_eq!(model.projects[0].folders, ["Services", "Core"]);
        assert_eq!(model.projects[0].path, "C:/work/src/A.csproj");
        assert!(
            model.projects[0]
                .dependencies
                .contains("C:/work/lib/B.fsproj")
        );
        assert!(model.configurations.contains(&("QA".into(), "x64".into())));
    }

    #[test]
    fn sln_reads_project_paths_solution_folder_and_configuration() {
        let model = load(
            "D:/repo/App.sln",
            r#"Microsoft Visual Studio Solution File, Format Version 12.00
Project("{2150E333-8FDC-42A3-9474-1A3956D46DE8}") = "Libraries", "Libraries", "{A}"
EndProject
Project("{OTHER}") = "Library", "src\Library.vbproj", "{B}"
EndProject
Global
 GlobalSection(NestedProjects) = preSolution
  {B} = {A}
 EndGlobalSection
 GlobalSection(SolutionConfigurationPlatforms) = preSolution
  Debug|Any CPU = Debug|Any CPU
 EndGlobalSection
EndGlobal"#,
        )
        .unwrap();
        assert_eq!(model.projects[0].folders, ["Libraries"]);
        assert_eq!(model.projects[0].path, "D:/repo/src/Library.vbproj");
        assert!(
            model
                .configurations
                .contains(&("Debug".into(), "Any CPU".into()))
        );
    }

    #[test]
    fn project_metadata_supports_multiple_frameworks_and_relative_references() {
        let details = project_details(
            "/repo/src/App.csproj",
            r#"<Project Sdk="Microsoft.NET.Sdk">
          <PropertyGroup><TargetFrameworks>net8.0;net10.0</TargetFrameworks></PropertyGroup>
          <ItemGroup><ProjectReference Include="../Core/Core.csproj"/></ItemGroup>
        </Project>"#,
        )
        .unwrap();
        assert_eq!(
            details.frameworks,
            ["net10.0", "net8.0"]
                .into_iter()
                .map(str::to_owned)
                .collect()
        );
        assert!(details.references.contains("/repo/Core/Core.csproj"));
    }

    #[test]
    fn resolves_windows_and_unix_relative_paths_without_escaping_roots() {
        assert_eq!(
            resolve("C:\\repo\\src", "..\\Core\\Core.csproj"),
            "C:/repo/Core/Core.csproj"
        );
        assert_eq!(
            resolve("/repo/src", "../../outside.csproj"),
            "/outside.csproj"
        );
        assert_eq!(resolve("", "C:\\repo\\App.sln"), "C:/repo/App.sln");
    }
}

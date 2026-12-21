//! Portable, folder-publish profiles. Project files are not modified by the parser.
use crate::{publish::Options, solution};
use std::collections::BTreeMap;

pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 80
        || name.trim() != name
        || name.ends_with('.')
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
    {
        return Err(
            "Use a profile name of 1–80 letters, digits, spaces, dots, hyphens or underscores."
                .into(),
        );
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
    {
        return Err("This profile name is reserved on Windows.".into());
    }
    Ok(())
}

pub fn directory(project: &str) -> String {
    solution::resolve(solution::parent(project), "Properties/PublishProfiles")
}

pub fn path(project: &str, name: &str) -> Result<String, String> {
    validate_name(name)?;
    if !solution::is_project(project) {
        return Err("Choose a .NET project first.".into());
    }
    Ok(solution::resolve(
        &directory(project),
        &format!("{name}.pubxml"),
    ))
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn to_xml(options: &Options, project: &str) -> Result<String, String> {
    options.arguments(project)?;
    if options.runtime_list()?.len() > 1
        || !options.runtimes.trim().is_empty()
        || !options.environment.is_empty()
        || !options.before_publish.is_empty()
        || !options.after_publish.is_empty()
        || options.clean_output
    {
        return Err("Export a single RID without environment variables, clean preflight, or pre/post tasks. Keep advanced options in the toolkit profile.".into());
    }
    // Expressions in a profile are MSBuild code, not literal form values.
    if ["$(", "@(", "%("]
        .iter()
        .any(|token| options.output.contains(token))
    {
        return Err("MSBuild expressions are not supported in exported folder profiles. Use a literal output folder.".into());
    }
    let mut xml =
        String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Project>\n  <PropertyGroup>\n");
    let mut add = |name: &str, value: &str| {
        if !value.is_empty() {
            xml.push_str(&format!("    <{name}>{}</{name}>\n", xml_escape(value)));
        }
    };
    add("PublishProtocol", "FileSystem");
    add("Configuration", options.configuration.trim());
    add("LastUsedBuildConfiguration", options.configuration.trim());
    add("TargetFramework", options.framework.trim());
    add("RuntimeIdentifier", options.runtime.trim());
    add("PublishDir", options.output.trim());
    add("PublishUrl", options.output.trim());
    for (name, value) in [
        ("SelfContained", options.self_contained),
        ("PublishReadyToRun", options.ready_to_run),
        ("PublishSingleFile", options.single_file),
        ("PublishTrimmed", options.trim),
        ("PublishAot", options.aot),
    ] {
        add(name, if value { "true" } else { "false" });
    }
    add("TrimMode", &options.trim_mode);
    add("DebugType", &options.debug_type);
    xml.push_str("  </PropertyGroup>\n</Project>\n");
    Ok(xml)
}

/// Imports only static, understood folder-publish properties. Never silently executes
/// custom targets, imports, conditions, deployment credentials or MSBuild expressions.
pub fn from_xml(xml: &str, project: &str) -> Result<Options, String> {
    let doc =
        roxmltree::Document::parse(xml).map_err(|e| format!("Invalid publish profile: {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "Project" || root.attributes().len() != 0 {
        return Err("Expected an ordinary MSBuild Project profile.".into());
    }
    let mut values = BTreeMap::new();
    for group in root.children().filter(|n| n.is_element()) {
        if group.tag_name().name() != "PropertyGroup" || group.attributes().len() != 0 {
            return Err("Only unconditional PropertyGroup elements are supported.".into());
        }
        for property in group.children().filter(|n| n.is_element()) {
            let key = property.tag_name().name();
            let text = property.text().unwrap_or("").trim();
            if property.attributes().len() != 0
                || property.children().any(|n| n.is_element())
                || ["$(", "@(", "%("].iter().any(|token| text.contains(token))
                || values.insert(key, text).is_some()
            {
                return Err(format!("Unsupported or duplicate profile property: {key}"));
            }
        }
    }
    let mut result = Options::default();
    let read = |key: &str| values.get(key).copied().unwrap_or("");
    let boolean = |key: &str| match read(key).to_ascii_lowercase().as_str() {
        "" | "false" => Ok(false),
        "true" => Ok(true),
        _ => Err(format!("Invalid Boolean property: {key}")),
    };
    for key in values.keys().copied() {
        match key {
            "PublishProtocol" | "WebPublishMethod" | "PublishProvider"
                if read(key).eq_ignore_ascii_case("FileSystem") =>
            {
                ()
            }
            "Configuration"
            | "LastUsedBuildConfiguration"
            | "TargetFramework"
            | "RuntimeIdentifier"
            | "PublishDir"
            | "PublishUrl"
            | "SelfContained"
            | "PublishReadyToRun"
            | "PublishSingleFile"
            | "PublishTrimmed"
            | "PublishAot"
            | "TrimMode"
            | "DebugType" => (),
            "DeleteExistingFiles" if read(key).eq_ignore_ascii_case("false") => (),
            // Visual Studio folder-profile metadata has no effect on the CLI form.
            "LastUsedPlatform"
            | "_TargetId"
            | "SiteUrlToLaunchAfterPublish"
            | "LaunchSiteAfterPublish" => (),
            _ => {
                return Err(format!(
                    "Unsupported publish property: {key}. Only static folder-publish profiles can be imported."
                ));
            }
        }
    }
    let configuration = read("Configuration");
    let last_config = read("LastUsedBuildConfiguration");
    if !configuration.is_empty() && !last_config.is_empty() && configuration != last_config {
        return Err("Profile specifies two different configurations.".into());
    }
    let configuration = if configuration.is_empty() {
        last_config
    } else {
        configuration
    };
    if !configuration.is_empty() {
        result.configuration = configuration.into();
    }
    let dir = read("PublishDir");
    let url = read("PublishUrl");
    if !dir.is_empty() && !url.is_empty() && dir != url {
        return Err(
            "PublishDir and PublishUrl differ; select one output destination manually.".into(),
        );
    }
    result.output = if dir.is_empty() { url } else { dir }.into();
    result.framework = read("TargetFramework").into();
    result.runtime = read("RuntimeIdentifier").into();
    result.self_contained = boolean("SelfContained")?;
    result.ready_to_run = boolean("PublishReadyToRun")?;
    result.single_file = boolean("PublishSingleFile")?;
    result.trim = boolean("PublishTrimmed")?;
    result.aot = boolean("PublishAot")?;
    result.trim_mode = read("TrimMode").into();
    result.debug_type = read("DebugType").into();
    result.arguments(project)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_profile_round_trip_preserves_publish_arguments() {
        let options = Options {
            output: "release & test/<app>".into(),
            runtime: "win-x64".into(),
            framework: "net10.0".into(),
            self_contained: true,
            single_file: true,
            ..Default::default()
        };
        let xml = to_xml(&options, "App.csproj").unwrap();
        assert!(xml.contains("release &amp; test/&lt;app&gt;"));
        let restored = from_xml(&xml, "App.csproj").unwrap();
        assert_eq!(
            options.arguments("App.csproj"),
            restored.arguments("App.csproj")
        );
    }
    #[test]
    fn visual_studio_folder_profile_import() {
        let options = from_xml(r#"<Project xmlns="http://schemas.microsoft.com/developer/msbuild/2003"><PropertyGroup><WebPublishMethod>FileSystem</WebPublishMethod><LastUsedBuildConfiguration>Debug</LastUsedBuildConfiguration><PublishUrl>bin/publish</PublishUrl></PropertyGroup></Project>"#, "App.csproj").unwrap();
        assert_eq!(options.configuration, "Debug");
        assert_eq!(options.output, "bin/publish");
    }
    #[test]
    fn rejects_active_or_ambiguous_profiles() {
        for xml in [
            "<Project><Import Project='elsewhere.props'/></Project>",
            "<Project><PropertyGroup Condition='true'/></Project>",
            "<Project><PropertyGroup><PublishDir>$(Secret)</PublishDir></PropertyGroup></Project>",
            "<Project><PropertyGroup><PublishDir>a</PublishDir><PublishUrl>b</PublishUrl></PropertyGroup></Project>",
            "<Project><PropertyGroup><PublishProtocol>MSDeploy</PublishProtocol></PropertyGroup></Project>",
        ] {
            assert!(from_xml(xml, "App.csproj").is_err(), "{xml}");
        }
    }
    #[test]
    fn profile_paths_never_escape_project() {
        for invalid in [
            "..",
            "../release",
            "CON",
            "a/b",
            "C:drive",
            "COM1",
            "a.",
            " x",
        ] {
            assert!(path("/repo/src/App.csproj", invalid).is_err());
        }
        assert_eq!(
            path("/repo/src/App.csproj", "Release Linux").unwrap(),
            "/repo/src/Properties/PublishProfiles/Release Linux.pubxml"
        );
    }
}

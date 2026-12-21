use std::collections::{BTreeMap, BTreeSet};

use openidea_plugin::{Error, Project, host};
use serde::{Deserialize, Serialize};

use crate::{nuget::Change, nuget_edit::edit_versions, solution};

const JOURNAL: &str = "nuget-pending-update";

#[derive(Deserialize, Serialize)]
pub(crate) struct Batch {
    root: String,
    target: String,
    scope_text: String,
    files: Vec<Snapshot>,
}

#[derive(Deserialize, Serialize)]
struct Snapshot {
    path: String,
    before: String,
    after: String,
}

fn check_disk(project: &Project, path: &str, expected: &str) -> Result<(), Error> {
    if project.read_bytes(path)? != expected.as_bytes() || project.read_file(path)? != expected {
        return Err(format!("{path} changed, has unsaved edits, or is not plain UTF-8. Save and rescan; non-UTF-8/BOM files must be edited manually.").into());
    }
    Ok(())
}

impl Batch {
    pub fn preview(project: &Project, target: &str, changes: &[Change]) -> Result<Self, Error> {
        let root = solution::resolve("", &project.root()?);
        let target = solution::resolve(&root, target);
        if changes.is_empty() {
            return Err("No changes selected.".into());
        }
        let target_text = project.read_file(&target)?;
        check_scope(project, &target, &target_text)?;
        let members = solution::load(&target, &target_text)?
            .projects
            .into_iter()
            .map(|p| p.path)
            .collect::<BTreeSet<_>>();
        let mut groups = BTreeMap::<String, Vec<Change>>::new();
        for change in changes {
            let path = solution::resolve(&root, &change.project);
            if !members.contains(&path) || !solution::is_project(&path) {
                return Err(format!("{path} is not a project in the selected scope.").into());
            }
            groups.entry(path).or_default().push(change.clone());
        }
        let mut files = Vec::new();
        for (path, changes) in groups {
            let before = project.read_file(&path)?;
            check_disk(project, &path, &before)?;
            let after =
                edit_versions(&before, &changes).map_err(|error| format!("{path}: {error}"))?;
            files.push(Snapshot {
                path,
                before,
                after,
            });
        }
        Ok(Self {
            root,
            target,
            scope_text: target_text,
            files,
        })
    }

    pub fn begin(&self, project: &Project) -> Result<(), Error> {
        if pending()? {
            return Err("Recover the previous NuGet update before starting a new one.".into());
        }
        self.check_workspace(project)?;
        check_scope(project, &self.target, &self.scope_text)?;
        for file in &self.files {
            check_disk(project, &file.path, &file.before)?;
        }
        let journal = serde_json::to_string(self).map_err(|e| e.to_string())?;
        host::storage::set(JOURNAL, &journal)?;
        for file in &self.files {
            let outcome = check_disk(project, &file.path, &file.before)
                .and_then(|()| project.write_file(&file.path, &file.after));
            if let Err(e) = outcome {
                return Err(self.fail(project, &e.to_string()));
            }
        }
        Ok(())
    }

    pub fn restore_args(&self) -> Vec<String> {
        vec![
            "restore".into(),
            self.target.clone(),
            "--locked-mode".into(),
            "--disable-build-servers".into(),
        ]
    }

    pub fn finish(&self, project: &Project) -> Result<(), Error> {
        self.check_workspace(project)?;
        for file in &self.files {
            check_disk(project, &file.path, &file.after)?;
        }
        host::storage::delete(JOURNAL)
    }

    pub fn fail(&self, project: &Project, reason: &str) -> Error {
        match self.rollback(project) {
            Ok(()) => format!("{reason}\nOriginal project files restored. Run Restore to refresh generated assets.").into(),
            Err(recovery) => format!("{reason}\nRollback incomplete; backup retained. {recovery}").into(),
        }
    }

    fn check_workspace(&self, project: &Project) -> Result<(), Error> {
        if solution::resolve("", &project.root()?) != self.root {
            return Err(format!("Open {} to recover this NuGet update.", self.root).into());
        }
        Ok(())
    }

    fn rollback(&self, project: &Project) -> Result<(), Error> {
        self.check_workspace(project)?;
        let mut failed = Vec::new();
        for file in self.files.iter().rev() {
            if check_disk(project, &file.path, &file.before).is_ok() {
                continue;
            }
            let attempt = check_disk(project, &file.path, &file.after)
                .and_then(|()| project.write_file(&file.path, &file.before))
                .and_then(|()| check_disk(project, &file.path, &file.before));
            if let Err(error) = attempt {
                failed.push(error.to_string());
            }
        }
        if !failed.is_empty() {
            return Err(failed.join("\n").into());
        }
        host::storage::delete(JOURNAL)
    }
}

fn check_scope(project: &Project, path: &str, expected: &str) -> Result<(), Error> {
    let bytes = project.read_bytes(path)?;
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    if bytes != expected.as_bytes() || project.read_file(path)? != expected {
        return Err(format!(
            "{path} changed, has unsaved edits, or is not UTF-8. Save and rescan."
        )
        .into());
    }
    Ok(())
}

pub(crate) fn pending() -> Result<bool, Error> {
    Ok(host::storage::get(JOURNAL)?.is_some())
}

pub(crate) fn recover(project: &Project) -> Result<bool, Error> {
    let Some(json) = host::storage::get(JOURNAL)? else {
        return Ok(false);
    };
    let batch: Batch = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    batch.rollback(project)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    const ORIGINAL: &str = "<Project><ItemGroup><PackageReference Include='Example' Version='1.0.0'/></ItemGroup></Project>";
    const UPDATED: &str = "<Project><ItemGroup><PackageReference Include='Example' Version='1.1.0'/></ItemGroup></Project>";

    fn fixture() -> (MockHost, Project, [Change; 2]) {
        let host = MockHost::install();
        host.add_file(
            "/project/App.slnx",
            "<Solution><Project Path='A.csproj'/><Project Path='B.csproj'/></Solution>",
        );
        host.add_file("A.csproj", ORIGINAL);
        host.add_file("B.csproj", ORIGINAL);
        let project = host.invocation().project().unwrap();
        let changes = ["A.csproj", "B.csproj"].map(|path| Change {
            project: path.into(),
            id: "Example".into(),
            before: "1.0.0".into(),
            after: "1.1.0".into(),
        });
        (host, project, changes)
    }

    #[test]
    fn finalizes_batch_only_after_restore_succeeded() {
        let (_host, project, changes) = fixture();
        let batch = Batch::preview(&project, "App.slnx", &changes).unwrap();
        assert_eq!(project.read_file("A.csproj").unwrap(), ORIGINAL);
        batch.begin(&project).unwrap();
        assert!(pending().unwrap());
        assert_eq!(project.read_file("A.csproj").unwrap(), UPDATED);
        assert_eq!(project.read_file("B.csproj").unwrap(), UPDATED);
        assert_eq!(
            batch.restore_args()[..3],
            ["restore", "/project/App.slnx", "--locked-mode"]
        );
        batch.finish(&project).unwrap();
        assert!(!pending().unwrap());
    }

    #[test]
    fn rollback_restores_all_projects_after_restore_failure() {
        let (_host, project, changes) = fixture();
        let batch = Batch::preview(&project, "App.slnx", &changes).unwrap();
        batch.begin(&project).unwrap();
        assert!(
            batch
                .fail(&project, "Restore failed")
                .to_string()
                .contains("Original project files restored")
        );
        assert_eq!(project.read_file("A.csproj").unwrap(), ORIGINAL);
        assert_eq!(project.read_file("B.csproj").unwrap(), ORIGINAL);
        assert!(!pending().unwrap());
    }

    #[test]
    fn stale_preview_does_not_modify_any_project() {
        let (host, project, changes) = fixture();
        let batch = Batch::preview(&project, "App.slnx", &changes).unwrap();
        let manual_edit = format!("{ORIGINAL}\n<!-- manual edit -->");
        host.add_file("B.csproj", &manual_edit);
        assert!(batch.begin(&project).is_err());
        assert_eq!(project.read_file("A.csproj").unwrap(), ORIGINAL);
        assert_eq!(project.read_file("B.csproj").unwrap(), manual_edit);
        assert!(!pending().unwrap());
    }

    #[test]
    fn recovery_never_overwrites_concurrent_edits_or_operates_in_another_workspace() {
        let (host, project, changes) = fixture();
        let batch = Batch::preview(&project, "App.slnx", &changes).unwrap();
        batch.begin(&project).unwrap();
        host.set_project_root(Some("/other"));
        assert!(recover(&host.invocation().project().unwrap()).is_err());
        host.set_project_root(Some("/project"));
        let manual_edit = format!("{UPDATED}\n<!-- manual edit -->");
        host.add_file("B.csproj", &manual_edit);
        assert!(recover(&project).is_err());
        assert_eq!(project.read_file("A.csproj").unwrap(), ORIGINAL);
        assert_eq!(project.read_file("B.csproj").unwrap(), manual_edit);
        assert!(pending().unwrap());
    }
}

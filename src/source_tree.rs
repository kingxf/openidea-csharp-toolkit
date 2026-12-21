use std::collections::BTreeSet;

use openidea_plugin::{Error, Project, views::TreeItem};

use crate::solution;

pub(crate) struct ProjectNode<'a> {
    pub path: &'a str,
    pub label: &'a str,
    pub parent: &'a str,
    pub slot: usize,
    pub expanded: bool,
    pub expanded_nodes: &'a BTreeSet<String>,
    pub dependencies: BTreeSet<String>,
}

pub(crate) fn append(
    items: &mut Vec<TreeItem>,
    project: &Project,
    node: ProjectNode<'_>,
) -> Result<(), Error> {
    let ProjectNode {
        path,
        label,
        parent,
        slot,
        expanded,
        expanded_nodes,
        mut dependencies,
    } = node;
    let key = format!("project:{slot}:{path}");
    let details = project
        .read_file(path)
        .map_err(|error| error.to_string())
        .and_then(|text| solution::project_details(path, &text));
    let mut item = TreeItem::new(&key, label).parent(parent).icon("project");
    match details {
        Ok(details) => {
            dependencies.extend(details.references);
            let frameworks = details
                .frameworks
                .into_iter()
                .collect::<Vec<_>>()
                .join(", ");
            if !frameworks.is_empty() {
                item = item.detail(&frameworks);
            }
            items.push(item.expandable(expanded));
        }
        Err(error) => {
            items.push(item.detail(&error));
            return Ok(());
        }
    }
    if !expanded {
        return Ok(());
    }

    if !dependencies.is_empty() {
        let group = format!("dependencies:{slot}");
        items.push(
            TreeItem::new(&group, "Dependencies")
                .parent(&key)
                .expandable(expanded_nodes.contains(&group)),
        );
        for dependency in dependencies {
            if project.exists(&dependency).unwrap_or(false) {
                items.push(
                    TreeItem::new(
                        &format!("file:dep-{slot}:{dependency}"),
                        solution::name(&dependency),
                    )
                    .parent(&group)
                    .detail(&dependency),
                );
            } else {
                items.push(
                    TreeItem::new(
                        &format!("external:{slot}:{dependency}"),
                        solution::name(&dependency),
                    )
                    .parent(&group)
                    .detail(&dependency),
                );
            }
        }
    }

    let root = solution::resolve("", &project.root()?);
    let dir = solution::parent(path).trim_end_matches('/');
    let Some(relative) = relative_to(dir, root.trim_end_matches('/')) else {
        return Ok(());
    };
    let glob = if relative.is_empty() || relative.contains(['*', '?', '[', ']', '{', '}']) {
        "**/*".to_owned()
    } else {
        format!("{relative}/**/*")
    };
    let files = project.find_files(&glob, 1500)?;
    let truncated = files.len() == 1500;
    let mut folders = BTreeSet::new();
    for file in files {
        let file = solution::resolve(&root, &file);
        let Some(relative) = relative_to(&file, dir) else {
            continue;
        };
        if relative.is_empty()
            || relative
                .split('/')
                .any(|part| matches!(part, "bin" | "obj" | ".git" | ".vs"))
        {
            continue;
        }
        let mut folder = String::new();
        let mut parent = key.clone();
        let mut segments = relative.split('/').peekable();
        while let Some(segment) = segments.next() {
            if segments.peek().is_none() {
                items.push(TreeItem::new(&format!("file:{slot}:{file}"), segment).parent(&parent));
            } else {
                folder.push('/');
                folder.push_str(segment);
                let folder_key = format!("source-folder:{slot}:{folder}");
                if folders.insert(folder_key.clone()) {
                    items.push(
                        TreeItem::new(&folder_key, segment)
                            .parent(&parent)
                            .icon("folder")
                            .expandable(expanded_nodes.contains(&folder_key)),
                    );
                }
                parent = folder_key;
            }
        }
    }
    if truncated {
        items.push(
            TreeItem::new(&format!("limit:{slot}"), "More files in Project view").parent(&key),
        );
    }
    Ok(())
}

fn relative_to<'a>(path: &'a str, base: &str) -> Option<&'a str> {
    let prefix = path.get(..base.len())?;
    let windows = base.as_bytes().get(1) == Some(&b':') || base.starts_with("//");
    if if windows {
        !prefix.eq_ignore_ascii_case(base)
    } else {
        prefix != base
    } {
        return None;
    }
    let tail = &path[base.len()..];
    if tail.is_empty() {
        Some(tail)
    } else {
        tail.strip_prefix('/')
    }
}

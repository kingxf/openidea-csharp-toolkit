//! Text-preserving edits for explicit, unconditional PackageReference versions.
use std::{collections::BTreeMap, ops::Range};

use crate::nuget::{Change, valid_id};

pub(crate) fn exact_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 128
        && version.as_bytes()[0].is_ascii_digit()
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
}

pub(crate) fn edit_versions(text: &str, changes: &[Change]) -> Result<String, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let project = doc.root_element();
    if project.tag_name().name() != "Project" {
        return Err("Expected an MSBuild Project element.".into());
    }
    let mut edits = Vec::<(Range<usize>, &str)>::new();
    let mut seen = BTreeMap::new();
    for change in changes {
        if !valid_id(&change.id) || !exact_version(&change.after) {
            return Err(format!(
                "An explicit package version is required for {}.",
                change.id
            ));
        }
        if seen.insert(change.id.to_ascii_lowercase(), ()).is_some() {
            return Err(format!("Duplicate update: {}", change.id));
        }
        let mut matches = project.descendants().filter(|n| {
            n.has_tag_name("PackageReference")
                && ["Include", "Update", "Remove"].iter().any(|key| {
                    n.attribute(*key)
                        .is_some_and(|id| id.eq_ignore_ascii_case(&change.id))
                })
        });
        let entry = matches
            .next()
            .ok_or_else(|| format!("{} is not a local PackageReference.", change.id))?;
        let group = entry.parent_element().ok_or("Missing ItemGroup")?;
        if matches.next().is_some()
            || !group.has_tag_name("ItemGroup")
            || group.parent_element() != Some(project)
            || entry.attribute("Condition").is_some()
            || group.attribute("Condition").is_some()
            || entry.attribute("Include").is_none()
            || entry.attribute("Update").is_some()
            || entry.attribute("Remove").is_some()
            || entry.attribute("VersionOverride").is_some()
            || entry
                .children()
                .any(|n| n.has_tag_name("Version") || n.has_tag_name("VersionOverride"))
        {
            return Err(format!(
                "{} is conditional, duplicated, or uses unsupported version metadata; edit it manually.",
                change.id
            ));
        }
        let version = entry.attribute_node("Version").ok_or_else(|| {
            format!(
                "{} does not have an explicit Version attribute (central or imported version).",
                change.id
            )
        })?;
        if !exact_version(version.value()) || version.value() != change.before {
            return Err(format!(
                "{} no longer matches the scanned explicit version '{}'; rescan or edit manually.",
                change.id, change.before
            ));
        }
        edits.push((version.range_value(), &change.after));
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut result = text.to_owned();
    for (range, value) in edits {
        result.replace_range(range, value);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(id: &str, before: &str, after: &str) -> Change {
        Change {
            project: "App.csproj".into(),
            id: id.into(),
            before: before.into(),
            after: after.into(),
        }
    }

    #[test]
    fn edits_only_version_values_in_one_snapshot() {
        let input = "<Project>\r\n<!-- member order and spacing are preserved -->\r\n<ItemGroup><PackageReference Include='A' Version = '1.0.0' /><PackageReference Version=\"2.0.0\" Include=\"B\" /></ItemGroup></Project>";
        let result = edit_versions(
            input,
            &[change("a", "1.0.0", "1.1.0"), change("b", "2.0.0", "3.0.0")],
        )
        .unwrap();
        assert_eq!(
            result,
            input.replace("1.0.0", "1.1.0").replace("2.0.0", "3.0.0")
        );
    }

    #[test]
    fn refuses_central_conditional_and_stale_edits() {
        for entry in [
            "<PackageReference Include='A'/>",
            "<PackageReference Include='A' Version='2.0.0'/>",
            "<PackageReference Include='A' Version='1.0.0' Condition='true'/>",
            "<PackageReference Include='A' Version='$(Version)'/>",
        ] {
            assert!(
                edit_versions(
                    &format!("<Project><ItemGroup>{entry}</ItemGroup></Project>"),
                    &[change("A", "1.0.0", "1.1.0")]
                )
                .is_err()
            );
        }
    }
}
